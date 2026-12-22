use actix_web::web::{Data, Json, Query};
use lemmy_api_utils::{context::LemmyContext, utils::check_community_mod_of_any_or_admin_action};
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_report_combined::{
  ReportCombinedViewInternal,
  api::{CommunityReportResponse, GetCommunityReport},
};
use lemmy_utils::error::LemmyResult;

/// Gets a single community report, for admins only.
pub async fn get_community_report(
  Query(data): Query<GetCommunityReport>,
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<CommunityReportResponse>> {
  check_community_mod_of_any_or_admin_action(&local_user_view, &mut context.pool()).await?;

  let community_report_view = ReportCombinedViewInternal::read_community_report_for_user(
    &mut context.pool(),
    &local_user_view,
    data.report_id,
  )
  .await?;

  Ok(Json(CommunityReportResponse {
    community_report_view,
  }))
}
