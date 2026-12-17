use activitypub_federation::config::Data;
use actix_web::web::Json;
use chrono::Utc;
use diesel_async::AsyncConnection;
use lemmy_api_utils::{context::LemmyContext, utils::is_admin};
use lemmy_db_schema::source::{
  local_user::{LocalUser, LocalUserUpdateForm},
  login_token::LoginToken,
  registration_application::{RegistrationApplication, RegistrationApplicationUpdateForm},
};
use lemmy_db_schema_file::newtypes::LocalUserId;
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_registration_applications::{
  RegistrationApplicationView,
  api::{ApproveRegistrationApplication, RegistrationApplicationResponse},
};
use lemmy_diesel_utils::{connection::get_conn, traits::Crud, utils::diesel_string_update};
use lemmy_email::account::{send_application_approved_email, send_application_denied_email};
use lemmy_utils::error::{LemmyError, LemmyErrorType, LemmyResult};

pub async fn approve_registration_application(
  Json(data): Json<ApproveRegistrationApplication>,
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<RegistrationApplicationResponse>> {
  let app_id = data.id;

  // Only let admins do this
  is_admin(&local_user_view)?;

  let pool = &mut context.pool();

  // Read the application and the user it belongs to, in order to check the admin hierarchy
  let registration_application = RegistrationApplication::read(pool, app_id).await?;
  let target_local_user = LocalUserView::read(pool, registration_application.local_user_id)
    .await?
    .local_user;

  // An admin can only approve or deny the application of an admin below them
  LocalUser::is_higher_admin_check(
    pool,
    local_user_view.person.id,
    vec![target_local_user.person_id],
  )
  .await?;

  // An admin's application can't be denied directly, as that would also log them out.
  // Their admin status has to be removed first.
  if !data.approve && target_local_user.admin {
    return Err(LemmyErrorType::NotHigherAdmin.into());
  }

  let conn = &mut get_conn(pool).await?;
  let tx_data = data.clone();
  let approved_user_id = conn
    .transaction::<LocalUserId, LemmyError, _>(async |conn| {
      // Update the registration with reason, admin_id
      let deny_reason = diesel_string_update(tx_data.deny_reason.as_deref());
      let app_form = RegistrationApplicationUpdateForm {
        admin_id: Some(Some(local_user_view.person.id)),
        deny_reason,
        updated_at: Some(Some(Utc::now())),
      };

      let registration_application =
        RegistrationApplication::update(&mut conn.into(), app_id, &app_form).await?;

      // Update the local_user row
      let local_user_form = LocalUserUpdateForm {
        accepted_application: Some(tx_data.approve),
        ..Default::default()
      };

      let approved_user_id = registration_application.local_user_id;
      LocalUser::update(&mut conn.into(), approved_user_id, &local_user_form).await?;

      Ok(approved_user_id)
    })
    .await?;

  let approved_local_user_view = LocalUserView::read(&mut context.pool(), approved_user_id).await?;
  if approved_local_user_view.local_user.email.is_some() {
    // Email sending may fail, but this won't revert the application approval
    if data.approve {
      send_application_approved_email(&approved_local_user_view, context.settings())?;
    } else {
      send_application_denied_email(
        &approved_local_user_view,
        data.deny_reason.clone(),
        context.settings(),
      )?;
    }
  }

  // A deny *can* occur after an approve, so this is necessary to log them out forcefully.
  if !data.approve {
    LoginToken::invalidate_all(&mut context.pool(), approved_user_id).await?;
  }

  // Read the view
  let registration_application =
    RegistrationApplicationView::read(&mut context.pool(), app_id).await?;

  Ok(Json(RegistrationApplicationResponse {
    registration_application,
  }))
}
