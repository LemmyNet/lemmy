use actix_web::web::{Data, Json};
use lemmy_api_utils::{
  context::LemmyContext,
  utils::{check_local_user_banned_or_deleted, check_password_correct, check_totp_2fa_valid},
};
use lemmy_db_schema::source::local_user::{LocalUser, LocalUserUpdateForm};
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_site::{
  SiteView,
  api::{ChangeEmail, SuccessResponse},
};
use lemmy_diesel_utils::{sensitive::SensitiveString, utils::diesel_string_update};
use lemmy_email::account::{notify_old_email_of_change, send_verification_email_if_required};
use lemmy_utils::error::{LemmyErrorType, LemmyResult};
use std::ops::Deref;

pub async fn change_email(
  Json(data): Json<ChangeEmail>,
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<SuccessResponse>> {
  check_local_user_banned_or_deleted(&local_user_view)?;

  let site_view = SiteView::read_local(&mut context.pool()).await?;
  let local_site = site_view.local_site;

  // Check the old password
  check_password_correct(&local_user_view, data.old_password.clone()).await?;

  // Check the totp if enabled
  if local_user_view.local_user.totp_2fa_enabled {
    check_totp_2fa_valid(
      &local_user_view,
      &data.totp_2fa_token,
      &context.settings().hostname,
    )?;
  }

  notify_old_email_of_change(&local_user_view, &data.email, context.settings())?;
  let email_deref = data.email.to_lowercase();
  let email = diesel_string_update(Some(email_deref.as_str()));

  // Removing the email needs no verification, write it directly
  if let Some(None) = &email {
    // When the site requires email, make sure email is not overwritten to a None value
    if local_site.email_verification_required {
      return Err(LemmyErrorType::EmailRequired.into());
    }
    let local_user_form = LocalUserUpdateForm {
      email: Some(None),
      email_verified: Some(false),
      ..Default::default()
    };
    LocalUser::update(
      &mut context.pool(),
      local_user_view.local_user.id,
      &local_user_form,
    )
    .await?;
  }
  // The new email is written directly like on signup, and only verified if the site requires it
  else if let Some(Some(email)) = &email {
    let previous_email = local_user_view.local_user.email.clone().unwrap_or_default();
    if previous_email.deref() != email {
      LocalUser::check_is_email_taken(&mut context.pool(), email).await?;

      let local_user_form = LocalUserUpdateForm {
        email: Some(Some(email.clone())),
        email_verified: Some(false),
        ..Default::default()
      };
      LocalUser::update(
        &mut context.pool(),
        local_user_view.local_user.id,
        &local_user_form,
      )
      .await?;

      let mut updated_view = local_user_view;
      updated_view.local_user.email = Some(SensitiveString::from(email.clone()));
      updated_view.local_user.email_verified = false;
      send_verification_email_if_required(
        &local_site,
        &updated_view,
        &mut context.pool(),
        context.settings(),
      )
      .await?;
    }
  }

  Ok(Json(SuccessResponse::default()))
}
