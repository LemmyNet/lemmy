use actix_web::{
  Error,
  HttpResponse,
  body::EitherBody,
  dev::{Service, ServiceRequest, ServiceResponse, Transform, forward_ready},
};
use core::future::Ready;
use futures_util::future::LocalBoxFuture;
use lemmy_api_utils::context::LemmyContext;
use lemmy_db_views_site::SiteView;
use std::{future::ready, rc::Rc};

/// Middleware for the ActivityPub and WebFinger routes.
///
/// These routes are always mounted, even if federation is disabled at startup, because
/// the `federation_enabled` setting can be changed at runtime while route mounting
/// happens once at startup. Instead this middleware checks the current setting for
/// every request, and responds with 404 (as if the routes were not mounted) while
/// federation is disabled. This way disabling federation takes effect immediately,
/// without a server restart.
#[derive(Clone)]
pub struct FederationEnabledMiddleware {
  context: LemmyContext,
}

impl FederationEnabledMiddleware {
  pub fn new(context: LemmyContext) -> Self {
    FederationEnabledMiddleware { context }
  }
}

impl<S, B> Transform<S, ServiceRequest> for FederationEnabledMiddleware
where
  S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
  S::Future: 'static,
  B: 'static,
{
  type Response = ServiceResponse<EitherBody<B>>;
  type Error = Error;
  type Transform = FederationEnabledService<S>;
  type InitError = ();
  type Future = Ready<Result<Self::Transform, Self::InitError>>;

  fn new_transform(&self, service: S) -> Self::Future {
    ready(Ok(FederationEnabledService {
      service: Rc::new(service),
      context: self.context.clone(),
    }))
  }
}

pub struct FederationEnabledService<S> {
  service: Rc<S>,
  context: LemmyContext,
}

impl<S, B> Service<ServiceRequest> for FederationEnabledService<S>
where
  S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
  S::Future: 'static,
  B: 'static,
{
  type Response = ServiceResponse<EitherBody<B>>;
  type Error = Error;
  type Future = LocalBoxFuture<'static, Result<Self::Response, Self::Error>>;

  forward_ready!(service);

  fn call(&self, req: ServiceRequest) -> Self::Future {
    let svc = self.service.clone();
    let context = self.context.clone();

    Box::pin(async move {
      let federation_enabled = SiteView::read_local(&mut context.pool())
        .await
        .map(|site_view| site_view.local_site.federation_enabled)
        // If the local site cant be read, pass the request through and let
        // the handler respond with the error.
        .unwrap_or(true);

      if !federation_enabled {
        let (req, _pl) = req.into_parts();
        let response = HttpResponse::NotFound().finish().map_into_right_body();
        return Ok(ServiceResponse::new(req, response));
      }

      svc.call(req).await.map(ServiceResponse::map_into_left_body)
    })
  }
}
