use actix_web::{
  HttpRequest,
  web::{Data, Json},
};
use bcrypt::verify;
use lemmy_api_utils::{
  claims::Claims,
  context::LemmyContext,
  utils::{
    check_email_verified,
    check_local_user_deleted,
    check_password_correct,
    check_registration_application,
    check_totp_2fa_valid,
  },
};
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_site::{
  SiteView,
  api::{Login, LoginResponse},
};
use lemmy_diesel_utils::sensitive::SensitiveString;
use lemmy_utils::error::{LemmyErrorType, LemmyResult};
use tokio::task::spawn_blocking;

pub async fn login(
  Json(data): Json<Login>,
  req: HttpRequest,
  context: Data<LemmyContext>,
) -> LemmyResult<Json<LoginResponse>> {
  let site_view = SiteView::read_local(&mut context.pool()).await?;

  // Fetch that username / email
  let username_or_email = data.username_or_email.clone();
  let local_user_view =
    match LocalUserView::find_by_email_or_name(&mut context.pool(), &username_or_email).await {
      Ok(o) => o,
      Err(e) => {
        dummy_bcrypt_verify(data.password.clone()).await?;
        return Err(e);
      }
    };

  // user registered via oauth and has no password (but dont reveal this to potential attacker)
  if local_user_view.local_user.password_encrypted.is_none() {
    dummy_bcrypt_verify(data.password).await?;
    return Err(LemmyErrorType::IncorrectLogin.into());
  }
  check_password_correct(&local_user_view, data.password.clone()).await?;
  check_local_user_deleted(&local_user_view)?;
  check_email_verified(&local_user_view, &site_view)?;

  check_registration_application(&local_user_view, &site_view.local_site, &mut context.pool())
    .await?;

  // Check the totp if enabled
  if local_user_view.local_user.totp_2fa_enabled {
    check_totp_2fa_valid(
      &local_user_view,
      &data.totp_2fa_token,
      &context.settings().hostname,
    )?;
  }

  let jwt = Claims::generate(
    local_user_view.local_user.id,
    data.stay_logged_in,
    req,
    &context,
  )
  .await?;

  Ok(Json(LoginResponse {
    jwt: Some(jwt.clone()),
    verify_email_sent: false,
    registration_created: false,
  }))
}

/// Run a dummy bcrypt verify for constant timing, so attackers can't find out
/// whether a username or password is valid from the response time.
async fn dummy_bcrypt_verify(password: SensitiveString) -> LemmyResult<()> {
  spawn_blocking(move || {
    let _ = verify(
      &password,
      "$2b$12$dt1Xr.ZGO8W1YtWoJRtpauM1.bkBt2C1Tck3XgZTSoBQRdGuYCTTy",
    );
  })
  .await?;
  Ok(())
}
