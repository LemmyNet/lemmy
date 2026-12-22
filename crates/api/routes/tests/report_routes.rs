//! End to end tests for `GET /api/v4/{post,comment,community,private_message}/report` through
//! the real route config and session middleware. The access matrix itself is tested in
//! `lemmy_api`, this checks the wiring: login, status codes, and that a report the caller may not
//! see gives exactly the same response as a report that does not exist.

#[cfg(test)]
mod tests {
  use activitypub_federation::config::FederationMiddleware;
  use actix_web::{
    App,
    body::to_bytes,
    dev::ServiceResponse,
    http::{StatusCode, header::AUTHORIZATION},
    test::{TestRequest, call_service, init_service},
    web::{Bytes, Data},
  };
  use lemmy_api_utils::{claims::Claims, context::LemmyContext};
  use lemmy_db_schema::{
    source::{
      community::{Community, CommunityActions, CommunityInsertForm, CommunityModeratorForm},
      instance::Instance,
      local_user::{LocalUser, LocalUserInsertForm},
      person::{Person, PersonInsertForm},
      post::{Post, PostInsertForm},
      post_report::{PostReport, PostReportForm},
    },
    traits::Reportable,
  };
  use lemmy_diesel_utils::{connection::DbPool, sensitive::SensitiveString, traits::Crud};
  use lemmy_routes::middleware::session::SessionMiddleware;
  use lemmy_utils::error::LemmyResult;
  use pretty_assertions::{assert_eq, assert_ne};
  use serial_test::serial;

  async fn create_user(
    pool: &mut DbPool<'_>,
    instance: &Instance,
    name: &str,
    admin: bool,
  ) -> LemmyResult<(Person, LocalUser)> {
    let person = Person::create(pool, &PersonInsertForm::test_form(instance.id, name)).await?;
    let form = if admin {
      LocalUserInsertForm::test_form_admin(person.id)
    } else {
      LocalUserInsertForm::test_form(person.id)
    };
    let local_user = LocalUser::create(pool, &form, vec![]).await?;
    Ok((person, local_user))
  }

  async fn create_community(
    pool: &mut DbPool<'_>,
    instance: &Instance,
    name: &str,
    moderator: &Person,
  ) -> LemmyResult<Community> {
    let form = CommunityInsertForm::new(instance.id, name.to_string(), "pubkey".to_string());
    let community = Community::create(pool, &form).await?;
    CommunityActions::join(
      pool,
      &CommunityModeratorForm::new(community.id, moderator.id),
    )
    .await?;
    Ok(community)
  }

  async fn body_of(res: ServiceResponse) -> (StatusCode, Bytes) {
    let status = res.status();
    let body = to_bytes(res.into_body()).await.unwrap_or_default();
    (status, body)
  }

  fn request(uri: &str, jwt: Option<&str>) -> TestRequest {
    let req = TestRequest::get().uri(uri);
    match jwt {
      Some(jwt) => req.insert_header((AUTHORIZATION, format!("Bearer {jwt}"))),
      None => req,
    }
  }

  /// Sends a GET request through the app and returns status and body
  macro_rules! get {
    ($app:expr, $uri:expr, $jwt:expr) => {
      body_of(call_service(&$app, request($uri, $jwt).to_request()).await).await
    };
  }

  #[tokio::test]
  #[serial]
  async fn test_report_routes_end_to_end() -> LemmyResult<()> {
    let config = LemmyContext::init_test_federation_config().await;
    let context = config.to_request_data();
    let pool = &mut context.pool();
    let rate_limit = context.rate_limit_cell().clone();

    let instance = Instance::read_or_create(pool, "report-route.tld").await?;
    let (_, admin) = create_user(pool, &instance, "rr_admin", true).await?;
    let (mod_a, mod_a_user) = create_user(pool, &instance, "rr_mod_a", false).await?;
    let (mod_b, mod_b_user) = create_user(pool, &instance, "rr_mod_b", false).await?;
    let (user, user_local) = create_user(pool, &instance, "rr_user", false).await?;
    let community_a = create_community(pool, &instance, "rr_community_a", &mod_a).await?;
    create_community(pool, &instance, "rr_community_b", &mod_b).await?;

    let post_form = PostInsertForm::new("reported post".into(), user.id, community_a.id);
    let post = Post::create(pool, &post_form).await?;
    let report = PostReport::report(
      pool,
      &PostReportForm {
        creator_id: user.id,
        post_id: post.id,
        original_post_name: post.name.clone(),
        original_post_url: None,
        original_post_body: None,
        reason: "spam".into(),
        violates_instance_rules: false,
      },
    )
    .await?;

    let app = init_service(
      App::new()
        .app_data(Data::new((*context).clone()))
        .wrap(FederationMiddleware::new(config.clone()))
        .wrap(SessionMiddleware::new((*context).clone()))
        .configure(|cfg| lemmy_api_routes::config(cfg, &rate_limit)),
    )
    .await;

    let jwt = |id| {
      let context = context.clone();
      async move {
        Claims::generate(id, None, TestRequest::default().to_http_request(), &context)
          .await
          .map(SensitiveString::into_inner)
      }
    };
    let admin_jwt = jwt(admin.id).await?;
    let mod_a_jwt = jwt(mod_a_user.id).await?;
    let mod_b_jwt = jwt(mod_b_user.id).await?;
    let user_jwt = jwt(user_local.id).await?;

    let uri = format!("/api/v4/post/report?report_id={}", report.id.0);
    let missing = format!("/api/v4/post/report?report_id={}", i32::MAX);

    // Moderator of the community and admin get the report
    for token in [&mod_a_jwt, &admin_jwt] {
      let (status, body) = get!(app, &uri, Some(token.as_str()));
      assert_eq!(StatusCode::OK, status);
      let res: serde_json::Value = serde_json::from_slice(&body)?;
      assert_eq!(
        Some(i64::from(report.id.0)),
        res
          .pointer("/post_report_view/post_report/id")
          .and_then(serde_json::Value::as_i64)
      );
    }

    // Moderator of another community: same response as for a missing report
    let foreign = get!(app, &uri, Some(mod_b_jwt.as_str()));
    assert_eq!(get!(app, &missing, Some(mod_b_jwt.as_str())), foreign);
    assert_ne!(StatusCode::OK, foreign.0);

    // Plain user (here also the reporter and the post creator) is rejected regardless of the id
    let plain = get!(app, &uri, Some(user_jwt.as_str()));
    assert_eq!(get!(app, &missing, Some(user_jwt.as_str())), plain);
    assert_ne!(StatusCode::OK, plain.0);

    // Without login: 401 on all four routes, the same as the neighbouring report list
    for kind in ["post", "comment", "community", "private_message"] {
      let uri = format!("/api/v4/{kind}/report?report_id=1");
      assert_eq!(StatusCode::UNAUTHORIZED, get!(app, &uri, None).0);
    }
    assert_eq!(
      StatusCode::UNAUTHORIZED,
      get!(app, "/api/v4/report/list", None).0
    );

    // Removing the moderator takes effect on the next request with the same token
    CommunityActions::leave(pool, &CommunityModeratorForm::new(community_a.id, mod_a.id)).await?;
    let former = get!(app, &uri, Some(mod_a_jwt.as_str()));
    assert_ne!(StatusCode::OK, former.0);
    assert_eq!(get!(app, &missing, Some(mod_a_jwt.as_str())), former);

    Instance::delete(pool, instance.id).await?;
    Ok(())
  }
}
