use activitypub_federation::{
  config::Data,
  fetch::object_id::ObjectId,
  http_signatures::generate_actor_keypair,
};
use actix_web::{HttpRequest, rt::time::sleep, web::Json};
use diesel_async::{AsyncConnection, AsyncPgConnection};
use lemmy_api_utils::{
  claims::Claims,
  context::LemmyContext,
  plugins::{LemmyPlugins, plugin_hook_after, plugin_hook_before, plugin_validate_captcha},
  utils::{
    check_email_verified,
    check_local_user_banned_or_deleted,
    check_registration_application,
    check_totp_2fa_valid,
    generate_featured_url,
    generate_followers_url,
    generate_inbox_url,
    generate_moderators_url,
    honeypot_check,
    password_length_check,
    slur_regex,
  },
};
use lemmy_apub_objects::objects::community::ApubCommunity;
use lemmy_db_schema::{
  source::{
    actor_language::SiteLanguage,
    community::{Community, CommunityActions, CommunityInsertForm, CommunityModeratorForm},
    language::Language,
    local_site::LocalSite,
    local_user::{LocalUser, LocalUserInsertForm},
    local_user_invite::{LocalUserInvite, LocalUserInviteUpdateForm},
    oauth_account::{OAuthAccount, OAuthAccountInsertForm},
    oauth_provider::AdminOAuthProvider,
    person::{Person, PersonInsertForm},
    post::{Post, PostActions, PostInsertForm, PostLikeForm},
    registration_application::{RegistrationApplication, RegistrationApplicationInsertForm},
  },
  traits::{ApubActor, Likeable},
};
use lemmy_db_schema_file::{enums::RegistrationMode, newtypes::OAuthProviderId};
use lemmy_db_views_community::CommunityView;
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_person::PersonView;
use lemmy_db_views_registration_applications::api::Register;
use lemmy_db_views_site::{
  SiteView,
  api::{AuthenticateWithOauth, LoginResponse},
};
use lemmy_diesel_utils::{connection::get_conn, pagination::PagedResponse, traits::Crud};
use lemmy_email::{
  account::send_verification_email_if_required,
  admin::send_new_applicant_email_to_admins,
  user_language,
};
use lemmy_utils::{
  error::{LemmyError, LemmyErrorExt, LemmyErrorType, LemmyResult},
  spawn_try_task,
  utils::{
    slurs::{check_slurs, check_slurs_opt},
    validation::is_valid_actor_name,
  },
};
use oauth2::{
  AuthType,
  AuthorizationCode,
  ClientId,
  ClientSecret,
  HttpResponse,
  PkceCodeVerifier,
  RedirectUrl,
  RequestTokenError,
  TokenResponse,
  TokenUrl,
  basic::{BasicClient, BasicTokenResponse},
};
use regex::Regex;
use serde::{Deserialize, Deserializer, de::IgnoredAny};
use std::{
  borrow::Cow,
  collections::{HashMap, HashSet},
  sync::LazyLock,
  time::Duration,
};
use tracing::info;
use url::Url;

/// A single claim from the userinfo endpoint. Providers are not consistent about the types, for
/// example the user id is a string in OpenID Connect but a number for Github.
#[derive(Deserialize)]
#[serde(untagged)]
enum OAuthClaim {
  Bool(bool),
  Number(serde_json::Number),
  String(String),
  #[serde(deserialize_with = "ignore_value")]
  Other,
}

fn ignore_value<'de, D: Deserializer<'de>>(deserializer: D) -> Result<(), D::Error> {
  IgnoredAny::deserialize(deserializer).map(|_| ())
}

/// Response from OAuth userinfo endpoint.
///
/// This doesn't use the claims from the `openidconnect` crate, because those require a `sub` claim.
/// Plain OAuth providers like Github don't have it, and admins can choose the id claim.
#[derive(Deserialize)]
struct OAuthUserInfo(HashMap<String, OAuthClaim>);

impl OAuthUserInfo {
  /// Reads a claim as text, ignoring empty strings and values which can't identify a user.
  fn claim(&self, name: &str) -> Option<String> {
    match self.0.get(name)? {
      OAuthClaim::String(s) if !s.is_empty() => Some(s.clone()),
      OAuthClaim::Number(n) => Some(n.to_string()),
      _ => None,
    }
  }

  /// Some oauth providers like github return null for email in some cases.
  /// See https://github.com/LemmyNet/lemmy/issues/6609
  fn email(&self) -> Option<String> {
    self.claim("email").map(|e| e.to_lowercase())
  }

  /// Only true if the provider explicitly verified the email.
  fn email_verified(&self) -> bool {
    matches!(self.0.get("email_verified"), Some(OAuthClaim::Bool(true)))
  }
}

pub async fn register(
  Json(data): Json<Register>,
  req: HttpRequest,
  context: Data<LemmyContext>,
) -> LemmyResult<Json<LoginResponse>> {
  let pool = &mut context.pool();
  let site_view = SiteView::read_local(pool).await?;
  let local_site = site_view.local_site.clone();
  let require_registration_application =
    local_site.registration_mode == RegistrationMode::RequireApplication;
  let token = data.token.as_deref();

  let local_user_invite = if local_site.registration_mode == RegistrationMode::RequireInvitation {
    let token = token.ok_or(LemmyErrorType::MissingInviteToken)?;
    let inv = LocalUserInvite::read_by_token(pool, token)
      .await
      .map_err(|_e| LemmyError::from(LemmyErrorType::InvalidInviteToken))?;
    if inv.is_expired() {
      return Err(LemmyErrorType::InvalidInviteToken.into());
    }
    Some(inv)
  } else {
    None
  };

  if local_site.registration_mode == RegistrationMode::Closed {
    return Err(LemmyErrorType::RegistrationClosed.into());
  }

  password_length_check(&data.password)?;
  honeypot_check(&data.honeypot)?;

  if local_site.email_verification_required && data.email.is_none() {
    return Err(LemmyErrorType::EmailRequired.into());
  }

  // make sure the registration answer is provided when the registration application is required
  if local_site.site_setup {
    validate_registration_answer(require_registration_application, &data.answer)?;
  }

  // Make sure passwords match
  if data.password != data.password_verify {
    return Err(LemmyErrorType::PasswordsDoNotMatch.into());
  }

  if local_site.site_setup && LemmyPlugins::get_or_init().is_captcha_plugin_loaded() {
    let answer = data.captcha_answer.clone().unwrap_or_default();
    let uuid = data.captcha_uuid.clone().unwrap_or_default();
    plugin_validate_captcha(answer, uuid).await?;
  }

  let slur_regex = slur_regex(&context).await?;
  check_slurs(&data.username, &slur_regex)?;
  check_slurs_opt(&data.answer, &slur_regex)?;

  Person::check_username_taken(pool, &data.username).await?;

  if let Some(email) = &data.email {
    LocalUser::check_is_email_taken(pool, email).await?;
  }

  // Automatically set their application as accepted, if they created this with open registration.
  // Also fixes a bug which allows users to log in when registrations are changed to closed.
  let accepted_application = Some(!require_registration_application);

  // Show nsfw content if param is true, or if content_warning exists
  let show_nsfw = data
    .show_nsfw
    .unwrap_or(site_view.site.content_warning.is_some());

  let language_tags = get_language_tags(&req);

  // Clear password before calling plugin hook
  let plugin_form = Register {
    password: Default::default(),
    password_verify: Default::default(),
    ..data.clone()
  };
  plugin_hook_before("local_user_before_register", plugin_form).await?;

  // Wrap the insert person, insert local user, and create registration,
  // in a transaction, so that if any fail, the rows aren't created.
  let conn = &mut get_conn(pool).await?;
  let tx_data = data.clone();
  let tx_context = context.clone();
  let user = conn
    .transaction::<LocalUserView, LemmyError, _>(async |conn| {
      // We have to create both a person, and local_user
      let person = create_person(tx_data.username.clone(), &site_view, &tx_context, conn).await?;

      // Create the local user
      let local_user_form = LocalUserInsertForm {
        email: tx_data.email.as_deref().map(str::to_lowercase),
        show_nsfw: Some(show_nsfw),
        accepted_application,
        invited_by_local_user_id: local_user_invite.as_ref().map(|inv| inv.local_user_id),
        ..LocalUserInsertForm::new(person.id, Some(tx_data.password.to_string()))
      };

      let local_user = create_local_user(
        conn,
        language_tags,
        local_user_form,
        &site_view.local_site,
        &tx_context,
      )
      .await?;

      if site_view.local_site.site_setup
        && require_registration_application
        && let Some(answer) = tx_data.answer.clone()
      {
        // Create the registration application
        let form = RegistrationApplicationInsertForm {
          local_user_id: local_user.id,
          answer,
        };

        RegistrationApplication::create(&mut conn.into(), &form).await?;
      }

      if let Some(inv) = local_user_invite {
        let new_uses_count = inv.uses_count + 1;
        if inv.max_uses.map(|m| new_uses_count >= m).unwrap_or(false) {
          LocalUserInvite::delete_by_token(&mut conn.into(), &inv.token).await?;
        } else {
          LocalUserInvite::update(
            &mut conn.into(),
            inv.id,
            &LocalUserInviteUpdateForm {
              uses_count: Some(new_uses_count),
            },
          )
          .await?;
        }
      }

      Ok(LocalUserView {
        person,
        local_user,
        banned: false,
        ban_expires_at: None,
      })
    })
    .await?;

  plugin_hook_after("local_user_after_register", &user);

  // Email the admins, only if email verification is not required
  if local_site.application_email_admins && !local_site.email_verification_required {
    send_new_applicant_email_to_admins(&data.username, pool, context.settings()).await?;
  }

  let mut login_response = LoginResponse {
    jwt: None,
    registration_created: false,
    verify_email_sent: false,
  };

  // Log the user in directly if the site is not setup, or email verification and application aren't
  // required
  if !local_site.site_setup
    || (!require_registration_application && !local_site.email_verification_required)
  {
    let jwt = Claims::generate(user.local_user.id, data.stay_logged_in, req, &context).await?;
    login_response.jwt = Some(jwt);
  } else {
    login_response.verify_email_sent = send_verification_email_if_required(
      &local_site,
      &user,
      &mut context.pool(),
      context.settings(),
    )
    .await?;

    if require_registration_application {
      login_response.registration_created = true;
    }
  }

  Ok(Json(login_response))
}

pub async fn authenticate_with_oauth(
  Json(data): Json<AuthenticateWithOauth>,
  req: HttpRequest,
  context: Data<LemmyContext>,
) -> LemmyResult<Json<LoginResponse>> {
  let pool = &mut context.pool();
  let site_view = SiteView::read_local(pool).await?;
  let local_site = site_view.local_site.clone();

  // Show nsfw content if param is true, or if content_warning exists
  let show_nsfw = data
    .show_nsfw
    .unwrap_or(site_view.site.content_warning.is_some());

  let language_tags = get_language_tags(&req);

  // validate inputs
  if data.oauth_provider_id == OAuthProviderId(0) || data.code.is_empty() || data.code.len() > 300 {
    return Err(LemmyErrorType::OauthAuthorizationInvalid.into());
  }

  // redirect_uri must point exactly at this instance's oauth callback
  let expected_redirect_uri = format!(
    "{}/oauth/callback",
    context.settings().get_protocol_and_hostname()
  );
  if data.redirect_uri.as_str() != expected_redirect_uri {
    return Err(LemmyErrorType::OauthAuthorizationInvalid.into());
  }

  // Fetch the OAUTH provider and make sure it's enabled
  let oauth_provider_id = data.oauth_provider_id;
  let oauth_provider = AdminOAuthProvider::read(pool, oauth_provider_id)
    .await
    .ok()
    .ok_or(LemmyErrorType::OauthAuthorizationInvalid)?;

  if !oauth_provider.enabled {
    return Err(LemmyErrorType::OauthAuthorizationInvalid.into());
  }

  // validate the PKCE challenge
  if oauth_provider.use_pkce {
    let code_verifier = data
      .pkce_code_verifier
      .as_deref()
      .ok_or(LemmyErrorType::OauthAuthorizationInvalid)?;
    check_code_verifier(code_verifier)?;
  }

  let token_response = oauth_request_access_token(
    &context,
    &oauth_provider,
    &data.code,
    data.pkce_code_verifier.as_deref(),
    &data.redirect_uri,
  )
  .await?;

  let user_info = oidc_get_user_info(
    &context,
    &oauth_provider,
    token_response.access_token().secret(),
  )
  .await?;

  let oauth_user_id = user_info
    .claim(&oauth_provider.id_claim)
    .ok_or(LemmyErrorType::OauthIdClaimMissing)?;

  let require_registration_application =
    local_site.registration_mode == RegistrationMode::RequireApplication;

  let mut login_response = LoginResponse {
    jwt: None,
    registration_created: false,
    verify_email_sent: false,
  };

  // Lookup user by oauth_user_id
  let mut local_user_view =
    LocalUserView::find_by_oauth_id(pool, oauth_provider.id, &oauth_user_id)
      .await
      .ok();

  let local_user = if let Some(user_view) = local_user_view {
    // user found by oauth_user_id => Login user
    let local_user = user_view.clone().local_user;

    check_local_user_banned_or_deleted(&user_view)?;
    check_email_verified(&user_view, &site_view)?;
    check_registration_application(&user_view, &site_view.local_site, pool).await?;
    check_totp_2fa_if_enabled(&user_view, &data.totp_2fa_token, &context)?;
    local_user
  } else {
    // User has never previously registered using oauth
    // Intentionally don't check for `local_site.registration_mode == RegistrationMode::Closed`
    // because login with new oauth accounts should always be possible.

    // prevent registration if registration is closed for OAUTH providers
    if !local_site.oauth_registration {
      return Err(LemmyErrorType::OauthRegistrationClosed.into());
    }

    // Extract the OAUTH email claim from the returned user_info
    let email = user_info.email();

    // Lookup user by OAUTH email and link accounts. Only match by email if the provider
    // explicitly verified it.
    let email_verified = user_info.email_verified();
    local_user_view = if let Some(email) = &email
      && email_verified
    {
      LocalUserView::find_by_email(pool, email).await.ok()
    } else {
      None
    };

    if let Some(user_view) = local_user_view {
      // user found by email => link and login if linking is allowed

      // we only allow linking by email when email_verification is required otherwise emails cannot
      // be trusted
      if oauth_provider.account_linking_enabled && site_view.local_site.email_verification_required
      {
        // WARNING:
        // If an admin switches the require_email_verification config from false to true,
        // users who signed up before the switch could have accounts with unverified emails falsely
        // marked as verified.

        check_local_user_banned_or_deleted(&user_view)?;
        check_email_verified(&user_view, &site_view)?;
        check_registration_application(&user_view, &site_view.local_site, pool).await?;
        check_totp_2fa_if_enabled(&user_view, &data.totp_2fa_token, &context)?;

        // Link with OAUTH => Login user
        let oauth_account_form =
          OAuthAccountInsertForm::new(user_view.local_user.id, oauth_provider.id, oauth_user_id);

        OAuthAccount::create(pool, &oauth_account_form).await?;

        user_view.local_user.clone()
      } else {
        return Err(LemmyErrorType::EmailAlreadyTaken.into());
      }
    } else {
      // No user was found by email => Register as new user
      login_response.registration_created =
        local_site.site_setup && require_registration_application;

      // Check if verification email can be sent before submitting transaction
      if local_site.email_verification_required && email.is_none() {
        return Err(LemmyErrorType::EmailRequired.into());
      }

      let username = oauth_username(
        oauth_provider.username_claim.as_deref(),
        &user_info,
        data.username.as_ref(),
      )?;

      // make sure the registration answer is provided when the registration application is required
      validate_registration_answer(require_registration_application, &data.answer)?;

      let slur_regex = slur_regex(&context).await?;

      // Clear auth data before calling plugin hook
      let plugin_data = AuthenticateWithOauth {
        code: String::new(),
        pkce_code_verifier: None,
        username: username.clone(),
        ..data.clone()
      };
      plugin_hook_before("local_user_oauth_before_register", plugin_data).await?;

      // Wrap the insert person, insert local user, and create registration,
      // in a transaction, so that if any fail, the rows aren't created.
      let conn = &mut get_conn(pool).await?;
      let tx_data = AuthenticateWithOauth {
        username,
        ..data.clone()
      };
      let tx_context = context.clone();
      let user = conn
        .transaction::<LocalUserView, LemmyError, _>(async |conn| {
          // make sure the username is provided
          let username = tx_data
            .username
            .as_ref()
            .ok_or(LemmyErrorType::RegistrationUsernameRequired)?;

          check_slurs(username, &slur_regex)?;
          check_slurs_opt(&tx_data.answer, &slur_regex)?;

          Person::check_username_taken(&mut conn.into(), username).await?;

          // We have to create a person, a local_user, and an oauth_account
          let person = create_person(username.clone(), &site_view, &tx_context, conn).await?;

          // Create the local user
          let local_user_form = LocalUserInsertForm {
            email,
            show_nsfw: Some(show_nsfw),
            accepted_application: Some(!require_registration_application),
            // Only mark the email as verified if the provider attests it and the admin
            // opted into auto verification. Otherwise send a verification email instead.
            email_verified: Some(oauth_provider.auto_verify_email && email_verified),
            ..LocalUserInsertForm::new(person.id, None)
          };

          let local_user = create_local_user(
            conn,
            language_tags,
            local_user_form,
            &site_view.local_site,
            &tx_context,
          )
          .await?;

          // Create the oauth account
          let oauth_account_form =
            OAuthAccountInsertForm::new(local_user.id, oauth_provider.id, oauth_user_id);

          OAuthAccount::create(&mut conn.into(), &oauth_account_form).await?;

          // prevent sign in until application is accepted
          if login_response.registration_created {
            // Create the registration application
            RegistrationApplication::create(
              &mut conn.into(),
              &RegistrationApplicationInsertForm {
                local_user_id: local_user.id,
                // We already check earlier that this Some, however using `ok_or` is cleaner
                // than unwrap or expect (which also requires clippy allow).
                answer: data
                  .answer
                  .ok_or(LemmyErrorType::RegistrationApplicationAnswerRequired)?,
              },
            )
            .await?;
          }
          Ok(LocalUserView {
            person,
            local_user,
            banned: false,
            ban_expires_at: None,
          })
        })
        .await?;

      plugin_hook_after("local_user_oauth_after_register", &user);

      // Check email is verified when required
      login_response.verify_email_sent = send_verification_email_if_required(
        &local_site,
        &user,
        &mut context.pool(),
        context.settings(),
      )
      .await?;
      user.local_user
    }
  };

  if !login_response.registration_created && !login_response.verify_email_sent {
    let jwt = Claims::generate(local_user.id, data.stay_logged_in, req, &context).await?;
    login_response.jwt = Some(jwt);
  }

  Ok(Json(login_response))
}

async fn create_person(
  username: String,
  site_view: &SiteView,
  context: &LemmyContext,
  conn: &mut AsyncPgConnection,
) -> Result<Person, LemmyError> {
  let actor_keypair = generate_actor_keypair()?;
  is_valid_actor_name(&username)?;
  let ap_id = Person::generate_local_actor_url(&username, context.settings())?;

  // Register the new person
  let person_form = PersonInsertForm {
    ap_id: Some(ap_id.clone()),
    inbox_url: Some(generate_inbox_url()?),
    private_key: Some(actor_keypair.private_key),
    ..PersonInsertForm::new(
      username.clone(),
      actor_keypair.public_key,
      site_view.site.instance_id,
    )
  };

  // insert the person
  let inserted_person = Person::create(&mut conn.into(), &person_form).await?;

  Ok(inserted_person)
}

fn get_language_tags(req: &HttpRequest) -> Vec<String> {
  req
    .headers()
    .get("Accept-Language")
    .map(|hdr| accept_language::parse(hdr.to_str().unwrap_or_default()))
    .iter()
    .flatten()
    // Remove the optional region code
    .map(|lang_str| lang_str.split('-').next().unwrap_or_default().to_string())
    .collect::<Vec<String>>()
}

async fn create_local_user(
  conn: &mut AsyncPgConnection,
  language_tags: Vec<String>,
  mut local_user_form: LocalUserInsertForm,
  local_site: &LocalSite,
  context: &Data<LemmyContext>,
) -> Result<LocalUser, LemmyError> {
  let conn_ = &mut conn.into();
  let all_languages = Language::read_all(conn_).await?;
  // use hashset to avoid duplicates
  let mut language_ids = HashSet::new();

  // Enable site languages. Ignored if all languages are enabled.
  let discussion_languages = SiteLanguage::read(conn_, local_site.site_id).await?;

  // Enable languages from `Accept-Language` header only if no site languages are set. Otherwise it
  // is possible that browser languages are only set to e.g. French, and the user won't see any
  // English posts.
  if !discussion_languages.is_empty() {
    for l in &language_tags {
      if let Some(found) = all_languages.iter().find(|all| &all.code == l) {
        language_ids.insert(found.id);
      }
    }
  }
  language_ids.extend(discussion_languages);

  let language_ids = language_ids.into_iter().collect();

  local_user_form.default_listing_type = Some(local_site.default_post_listing_type);
  local_user_form.post_listing_mode = Some(local_site.default_post_listing_mode);
  // If its the initial site setup, they are an admin
  local_user_form.admin = Some(!local_site.site_setup);
  local_user_form.interface_language = language_tags.first().cloned();
  let inserted_local_user = LocalUser::create(conn_, &local_user_form, language_ids).await?;

  // If we are setting up a new site, fetch initial communities and create welcome post.
  if !local_site.site_setup {
    local_user_form.admin = Some(true);
    create_welcome_post(inserted_local_user.clone(), context);
    fetch_community_list(context.clone());
  }

  Ok(inserted_local_user)
}

fn validate_registration_answer(
  require_registration_application: bool,
  answer: &Option<String>,
) -> LemmyResult<()> {
  if require_registration_application && answer.is_none() {
    return Err(LemmyErrorType::RegistrationApplicationAnswerRequired.into());
  }

  Ok(())
}

async fn oauth_request_access_token(
  context: &Data<LemmyContext>,
  oauth_provider: &AdminOAuthProvider,
  code: &str,
  pkce_code_verifier: Option<&str>,
  redirect_uri: &Url,
) -> LemmyResult<BasicTokenResponse> {
  let client = BasicClient::new(ClientId::new(oauth_provider.client_id.clone()))
    .set_client_secret(ClientSecret::new(
      oauth_provider.client_secret.clone().into_inner(),
    ))
    // Send client id and secret as form params instead of using the basic auth header
    .set_auth_type(AuthType::RequestBody)
    .set_token_uri(TokenUrl::from_url(
      oauth_provider.token_endpoint.inner().clone(),
    ));

  let mut token_request = client
    .exchange_code(AuthorizationCode::new(code.to_string()))
    .set_redirect_uri(Cow::Owned(RedirectUrl::from_url(redirect_uri.clone())));

  if let Some(code_verifier) = pkce_code_verifier {
    token_request =
      token_request.set_pkce_verifier(PkceCodeVerifier::new(code_verifier.to_string()));
  }

  // The oauth2 crate doesn't support reqwest-middleware, so pass the request on to our own client
  let http_client = |request: oauth2::HttpRequest| async move {
    let response = context
      .client()
      .execute(request.try_into()?)
      .await?
      .error_for_status()?;
    Ok::<_, reqwest_middleware::Error>(HttpResponse::new(response.bytes().await?.to_vec()))
  };

  // Request an Access Token from the OAUTH provider
  let token_response = token_request.request_async(&http_client).await;

  let error_type = match &token_response {
    Err(RequestTokenError::Request(e)) if e.is_status() => {
      LemmyErrorType::OauthTokenRequestErrorStatus
    }
    Err(RequestTokenError::Request(_)) => LemmyErrorType::OauthTokenRequestSendFailed,
    _ => LemmyErrorType::OauthTokenResponseParseFailed,
  };
  token_response.with_lemmy_type(error_type)
}

async fn oidc_get_user_info(
  context: &Data<LemmyContext>,
  oauth_provider: &AdminOAuthProvider,
  access_token: &str,
) -> LemmyResult<OAuthUserInfo> {
  // Request the user info from the OAUTH provider
  let response = context
    .client()
    .get(oauth_provider.userinfo_endpoint.as_str())
    .header("Accept", "application/json")
    .bearer_auth(access_token)
    .send()
    .await
    .with_lemmy_type(LemmyErrorType::OauthUserInfoRequestSendFailed)?
    .error_for_status()
    .with_lemmy_type(LemmyErrorType::OauthUserInfoErrorStatus)?;

  // Extract the OAUTH user_id claim from the returned user_info
  let user_info = response
    .json::<OAuthUserInfo>()
    .await
    .with_lemmy_type(LemmyErrorType::OauthUserInfoParseFailed)?;

  Ok(user_info)
}

/// The name of a new user: the value of the provider's username claim if it has one, otherwise the
/// name the user chose.
fn oauth_username(
  username_claim: Option<&str>,
  user_info: &OAuthUserInfo,
  chosen: Option<&String>,
) -> LemmyResult<Option<String>> {
  match username_claim {
    Some(claim) => Ok(Some(
      user_info
        .claim(claim)
        .ok_or(LemmyErrorType::OauthUsernameClaimMissing)?,
    )),
    None => Ok(chosen.cloned()),
  }
}

fn check_totp_2fa_if_enabled(
  user_view: &LocalUserView,
  totp_token: &Option<String>,
  context: &Data<LemmyContext>,
) -> LemmyResult<()> {
  if user_view.local_user.totp_2fa_enabled {
    check_totp_2fa_valid(user_view, totp_token, &context.settings().hostname)?;
  }
  Ok(())
}

#[expect(clippy::expect_used)]
fn check_code_verifier(code_verifier: &str) -> LemmyResult<()> {
  static VALID_CODE_VERIFIER_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9\-._~]{43,128}$").expect("compile regex"));

  let check = VALID_CODE_VERIFIER_REGEX.is_match(code_verifier);

  if check {
    Ok(())
  } else {
    Err(LemmyErrorType::InvalidCodeVerifier.into())
  }
}

fn fetch_community_list(context: Data<LemmyContext>) {
  // Only do this in release mode.
  if cfg!(debug_assertions) {
    return;
  }

  spawn_try_task(async move {
    let instances = context
      .settings()
      .setup
      .clone()
      .unwrap_or_default()
      .bootstrap_instances;
    let mut communities: Vec<ObjectId<ApubCommunity>> = vec![];
    for i in instances {
      info!("Trying to fetch community list from {i}");
      let res = context
        .client()
        .get(format!(
          "https://{i}/api/v4/community/list?type_=all&sort=active_monthly&limit=50"
        ))
        .send()
        .await;
      if let Ok(res) = res
        && let Ok(json) = res.json::<PagedResponse<CommunityView>>().await
      {
        communities = json
          .items
          .into_iter()
          // exclude nsfw
          .filter(|c| !c.community.nsfw)
          .map(|c| c.community.ap_id.into())
          .collect();
        info!("Successfully fetched community list from {i}");
        break;
      }
      info!("Failed to fetch community list from {i}");
    }
    // also prefetch these two communities as they are linked in the welcome post
    communities.insert(0, "https://lemmy.ml/c/announcements".parse()?);
    communities.insert(0, "https://lemmy.ml/c/lemmy".parse()?);

    // Fetch communities themselves
    let tasks = communities.iter().map(|c| async {
      let context = context.reset_request_count();
      c.dereference(&context).await.ok();
    });

    // This could be made faster by running tasks in parallel with try_join_all or
    // FuturesUnordered. However that causes massive slowdown as each community fetch
    // starts additional background tasks to fetch moderators, recent posts etc. So we
    // need to run it one by one and sleep in between.
    for t in tasks {
      t.await;
      sleep(Duration::from_secs(1)).await;
    }

    Ok(())
  })
}

fn create_welcome_post(local_user: LocalUser, context: &LemmyContext) {
  let context = context.clone();

  spawn_try_task(async move {
    let pool = &mut context.pool();
    let site = SiteView::read_local(pool).await?;
    let admins = PersonView::list_admins(None, site.instance.id, &mut context.pool()).await?;
    let initial_user = admins.first();

    let person = SiteView::read_system_account(&mut context.pool()).await?;

    // Create main community
    let community_name = "main".to_string();
    let community_ap_id = Community::generate_local_actor_url(&community_name, context.settings())?;
    let keypair = generate_actor_keypair()?;
    let community_form = CommunityInsertForm {
      ap_id: Some(community_ap_id.clone()),
      title: Some("Main".to_string()),
      private_key: Some(keypair.private_key),
      followers_url: Some(generate_followers_url(&community_ap_id)?),
      inbox_url: Some(generate_inbox_url()?),
      moderators_url: Some(generate_moderators_url(&community_ap_id)?),
      featured_url: Some(generate_featured_url(&community_ap_id)?),
      ..CommunityInsertForm::new(site.site.instance_id, community_name, keypair.public_key)
    };
    let community = Community::create(pool, &community_form).await?;

    // Add initial admin user as community mod (not necessary but looks cleaner)
    if let Some(initial_user) = initial_user {
      let mod_form = CommunityModeratorForm::new(community.id, initial_user.person.id);
      CommunityActions::join(pool, &mod_form).await?;
    }

    // Create post in this community with getting started info
    let lang = user_language(&local_user);
    let title = lang.welcome_post_title().to_string();
    let body = lang.welcome_post_body().to_string();
    let post_form = PostInsertForm {
      body: Some(body),
      featured_local: Some(true),
      ..PostInsertForm::new(title, person.id, community.id)
    };
    let post = Post::create(pool, &post_form).await?;

    // Own upvote for post
    let like_form = PostLikeForm::new(post.id, person.id, Some(true));
    PostActions::like(&mut context.pool(), &like_form).await?;

    Ok(())
  })
}

#[cfg(test)]
mod tests {
  use super::{OAuthUserInfo, oauth_username};
  use lemmy_utils::error::{LemmyErrorType, LemmyResult};
  use serde_json::json;

  fn user_info(json: serde_json::Value) -> LemmyResult<OAuthUserInfo> {
    Ok(serde_json::from_value(json)?)
  }

  #[test]
  fn read_oidc_claims() -> LemmyResult<()> {
    let user_info = user_info(json!({
      "sub": "1234",
      "email": "Alice@Example.com",
      "email_verified": true,
      "address": { "country": "NL" },
      "groups": ["admin"],
    }))?;

    assert_eq!(Some("1234".to_string()), user_info.claim("sub"));
    assert_eq!(Some("alice@example.com".to_string()), user_info.email());
    assert!(user_info.email_verified());
    for claim in ["address", "groups", "email_verified", "missing"] {
      assert_eq!(None, user_info.claim(claim));
    }
    Ok(())
  }

  #[test]
  fn read_github_claims() -> LemmyResult<()> {
    let user_info = user_info(json!({ "id": 583231, "login": "octocat", "email": null }))?;

    assert_eq!(Some("583231".to_string()), user_info.claim("id"));
    assert_eq!(None, user_info.email());
    assert!(!user_info.email_verified());
    Ok(())
  }

  #[test]
  fn email_is_only_verified_by_true() -> LemmyResult<()> {
    for email_verified in [json!(false), json!("true"), json!(1), json!(null)] {
      let user_info = user_info(json!({ "sub": "1234", "email_verified": email_verified }))?;
      assert!(!user_info.email_verified());
    }
    Ok(())
  }

  #[test]
  fn username_claim_overrides_chosen_name() -> LemmyResult<()> {
    let user_info = user_info(json!({ "sub": "1234", "preferred_username": "alice" }))?;
    let chosen = "mallory".to_string();

    let username = oauth_username(Some("preferred_username"), &user_info, Some(&chosen))?;

    assert_eq!(Some("alice".to_string()), username);
    Ok(())
  }

  #[test]
  fn without_username_claim_the_user_chooses() -> LemmyResult<()> {
    let user_info = user_info(json!({ "sub": "1234", "preferred_username": "alice" }))?;
    let chosen = "bob".to_string();

    assert_eq!(
      Some(chosen.clone()),
      oauth_username(None, &user_info, Some(&chosen))?
    );
    assert_eq!(None, oauth_username(None, &user_info, None)?);
    Ok(())
  }

  #[test]
  fn missing_or_empty_username_claim_fails() -> LemmyResult<()> {
    let user_info = user_info(json!({ "sub": "1234", "preferred_username": "" }))?;
    let chosen = "bob".to_string();

    for claim in ["preferred_username", "nickname"] {
      let username = oauth_username(Some(claim), &user_info, Some(&chosen));
      assert_eq!(
        Some(LemmyErrorType::OauthUsernameClaimMissing),
        username.err().map(|e| e.error_type)
      );
    }
    Ok(())
  }
}
