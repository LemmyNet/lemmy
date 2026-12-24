//! Regression tests for https://github.com/LemmyNet/lemmy/issues/6853
//!
//! An empty-path federation `scope("")` must not be registered before `/nodeinfo`, `/feeds`,
//! or `/sitemap.xml`, or those paths incorrectly return 404.
#![expect(clippy::tests_outside_test_module)]

use actix_web::{
  App,
  http::StatusCode,
  test::{self, TestRequest},
  web::{self, Data},
};
use lemmy_api_utils::context::LemmyContext;
use lemmy_routes::{
  feeds,
  middleware::federation::FederationEnabledMiddleware,
  nodeinfo,
  webfinger,
};
use lemmy_server::configure_federated_and_public_routes;
use lemmy_utils::rate_limit::RateLimit;
use serial_test::serial;
use std::ops::Deref;

/// Mirrors the broken route order from PR #6845 (federation scope before public routes).
fn configure_routes_broken_order(
  cfg: &mut web::ServiceConfig,
  context: LemmyContext,
  rate_limit: &RateLimit,
) {
  cfg
    .service(
      web::scope("")
        .wrap(FederationEnabledMiddleware::new(context))
        .configure(lemmy_apub::http::routes::config)
        .configure(webfinger::config),
    )
    .configure(|cfg| feeds::config(cfg, rate_limit))
    .configure(nodeinfo::config)
    .service(
      web::scope("/sitemap.xml")
        .wrap(rate_limit.message())
        .route("", web::get().to(lemmy_api::sitemap::get_sitemap)),
    );
}

macro_rules! init_route_test_app {
  ($configure:expr) => {{
    let context_data = LemmyContext::init_test_context().await;
    let context = context_data.deref().clone();
    let rate_limit = context.rate_limit_cell().clone();
    test::init_service(
      App::new()
        .app_data(Data::new(context.clone()))
        .configure(|cfg| $configure(cfg, context, &rate_limit)),
    )
    .await
  }};
}

#[tokio::test]
#[serial]
async fn broken_route_order_returns_404_for_public_paths() {
  let app = init_route_test_app!(configure_routes_broken_order);

  for path in ["/nodeinfo/2.1", "/feeds/all.xml", "/sitemap.xml"] {
    let req = TestRequest::get().uri(path).to_request();
    let res = test::call_service(&app, req).await;
    assert_eq!(
      res.status(),
      StatusCode::NOT_FOUND,
      "{path} should 404 when federation scope is registered before public routes"
    );
  }
}

#[tokio::test]
#[serial]
async fn fixed_route_order_reaches_public_route_handlers() {
  let app = init_route_test_app!(configure_federated_and_public_routes);

  let nodeinfo_req = TestRequest::get().uri("/nodeinfo/2.1").to_request();
  let nodeinfo_res = test::call_service(&app, nodeinfo_req).await;
  assert_ne!(
    nodeinfo_res.status(),
    StatusCode::NOT_FOUND,
    "/nodeinfo/2.1 must reach the nodeinfo handler"
  );

  let feeds_req = TestRequest::get().uri("/feeds/all.xml").to_request();
  let feeds_res = test::call_service(&app, feeds_req).await;
  assert_ne!(
    feeds_res.status(),
    StatusCode::NOT_FOUND,
    "/feeds/all.xml must reach the feeds handler"
  );

  let sitemap_req = TestRequest::get().uri("/sitemap.xml").to_request();
  let sitemap_res = test::call_service(&app, sitemap_req).await;
  assert_ne!(
    sitemap_res.status(),
    StatusCode::NOT_FOUND,
    "/sitemap.xml must reach the sitemap handler"
  );

  // Federation scope routes must still be mounted after the reorder.
  let site_req = TestRequest::get().uri("/").to_request();
  let site_res = test::call_service(&app, site_req).await;
  assert_ne!(
    site_res.status(),
    StatusCode::NOT_FOUND,
    "ActivityPub site route must remain reachable"
  );
}
