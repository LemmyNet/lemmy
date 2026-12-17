use actix_web::{
  HttpRequest,
  web::{Data, Json},
};
use bcrypt::verify;
use lemmy_api_utils::{
  claims::Claims,
  context::LemmyContext,
  utils::{check_local_user_banned_or_deleted, check_totp_2fa_valid, password_length_check},
};
use lemmy_db_schema::source::{
  local_user::{LocalUser, LocalUserUpdateForm},
  login_token::LoginToken,
};
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_site::{
  SiteView,
  api::{ChangeAuth, LoginResponse},
};
use lemmy_diesel_utils::utils::diesel_string_update;
use lemmy_email::account::send_verification_email;
use lemmy_utils::error::{LemmyErrorType, LemmyResult};
use std::ops::Deref;
use tokio::task::spawn_blocking;

pub async fn change_auth(
  Json(data): Json<ChangeAuth>,
  req: HttpRequest,
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<LoginResponse>> {
  check_local_user_banned_or_deleted(&local_user_view)?;

  let password_changed = data.new_password.is_some();
  let email_changed = data.email.is_some();
  if !password_changed && !email_changed {
    return Err(LemmyErrorType::CouldntUpdate.into());
  }

  let site_view = SiteView::read_local(&mut context.pool()).await?;
  let local_site = site_view.local_site;

  // Check the old password
  if let Some(password_encrypted) = local_user_view.local_user.password_encrypted.clone() {
    let valid = spawn_blocking(move || verify(&data.old_password, &password_encrypted).ok())
      .await?
      .unwrap_or_default();
    if !valid {
      return Err(LemmyErrorType::IncorrectLogin.into());
    }
  };

  // Check the totp if enabled
  if local_user_view.local_user.totp_2fa_enabled {
    check_totp_2fa_valid(
      &local_user_view,
      &data.totp_2fa_token,
      &context.settings().hostname,
    )?;
  }

  let mut verify_email_sent = false;
  if email_changed {
    let email_deref = data.email.as_deref().map(str::to_lowercase);
    let email = diesel_string_update(email_deref.as_deref());

    match email {
      // Removing the email needs no verification, write it directly
      Some(None) => {
        // When the site requires email, make sure email is not overwritten to a None value
        if local_site.email_verification_required {
          return Err(LemmyErrorType::EmailRequired.into());
        }
        let local_user_form = LocalUserUpdateForm {
          email: Some(None),
          ..Default::default()
        };
        LocalUser::update(
          &mut context.pool(),
          local_user_view.local_user.id,
          &local_user_form,
        )
        .await?;
      }
      // If email was changed, check that it is not taken and send verification mail. The new
      // email is written to local_user table via verify_email.rs
      Some(Some(email)) => {
        let previous_email = local_user_view.local_user.email.clone().unwrap_or_default();
        if previous_email.deref() != email {
          LocalUser::check_is_email_taken(&mut context.pool(), &email).await?;
          send_verification_email(
            &local_site,
            &local_user_view,
            email.into(),
            &mut context.pool(),
            context.settings(),
          )
          .await?;
          verify_email_sent = true;
        }
      }
      None => {}
    }
  }

  let mut jwt = None;
  if password_changed {
    let new_password = data.new_password.clone().unwrap_or_default();
    password_length_check(&new_password)?;

    // Make sure passwords match
    if Some(new_password.deref()) != data.new_password_verify.as_deref() {
      return Err(LemmyErrorType::PasswordsDoNotMatch.into());
    }

    let updated_local_user = LocalUser::update_password(
      &mut context.pool(),
      local_user_view.local_user.id,
      &new_password,
    )
    .await?;

    LoginToken::invalidate_all(&mut context.pool(), local_user_view.local_user.id).await?;

    // Return the jwt
    jwt = Some(Claims::generate(updated_local_user.id, data.stay_logged_in, req, &context).await?);
  }

  Ok(Json(LoginResponse {
    jwt,
    verify_email_sent,
    registration_created: false,
  }))
}
