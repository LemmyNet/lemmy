use actix_web::{
  HttpRequest,
  web::{Data, Json},
};
use lemmy_api_utils::{
  claims::Claims,
  context::LemmyContext,
  utils::{
    check_local_user_banned_or_deleted,
    check_password_correct,
    check_totp_2fa_valid,
    password_length_check,
  },
};
use lemmy_db_schema::source::{local_user::LocalUser, login_token::LoginToken};
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_site::api::{ChangePassword, LoginResponse};
use lemmy_utils::error::{LemmyErrorType, LemmyResult};

pub async fn change_password(
  Json(data): Json<ChangePassword>,
  req: HttpRequest,
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<LoginResponse>> {
  check_local_user_banned_or_deleted(&local_user_view)?;
  password_length_check(&data.new_password)?;

  // Make sure passwords match
  if data.new_password != data.new_password_verify {
    return Err(LemmyErrorType::PasswordsDoNotMatch.into());
  }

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

  let updated_local_user = LocalUser::update_password(
    &mut context.pool(),
    local_user_view.local_user.id,
    &data.new_password,
  )
  .await?;

  LoginToken::invalidate_all(&mut context.pool(), local_user_view.local_user.id).await?;

  // Return the jwt
  Ok(Json(LoginResponse {
    jwt: Some(Claims::generate(updated_local_user.id, data.stay_logged_in, req, &context).await?),
    verify_email_sent: false,
    registration_created: false,
  }))
}
