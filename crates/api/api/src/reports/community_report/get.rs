use actix_web::web::{Data, Json, Query};
use lemmy_api_utils::{context::LemmyContext, utils::check_community_mod_of_any_or_admin_action};
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_report_combined::{
  ReportCombinedView,
  api::{CommunityReportResponse, GetCommunityReport},
  impls::{ReportCombinedQuery, ReportIdFilter},
};
use lemmy_utils::error::{LemmyErrorType, LemmyResult};

/// Gets a single community report, for admins only.
///
/// Uses the same check and the same query as `list_reports`, filtered to this id. A report the
/// user may not see gives the same error as one that doesn't exist.
pub async fn get_community_report(
  Query(data): Query<GetCommunityReport>,
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<CommunityReportResponse>> {
  check_community_mod_of_any_or_admin_action(&local_user_view, &mut context.pool()).await?;

  let report = ReportCombinedQuery::read(
    &mut context.pool(),
    &local_user_view,
    ReportIdFilter::Community(data.report_id),
  )
  .await?;
  let ReportCombinedView::Community(community_report_view) = report else {
    return Err(LemmyErrorType::NotFound.into());
  };

  Ok(Json(CommunityReportResponse {
    community_report_view,
  }))
}
