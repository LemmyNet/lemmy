use actix_web::web::{Data, Json, Query};
use lemmy_api_utils::{context::LemmyContext, utils::check_community_mod_of_any_or_admin_action};
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_report_combined::{
  ReportCombinedViewInternal,
  api::{GetPostReport, PostReportResponse},
};
use lemmy_utils::error::LemmyResult;

/// Gets a single post report, for admins and moderators of its community only.
pub async fn get_post_report(
  Query(data): Query<GetPostReport>,
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<PostReportResponse>> {
  check_community_mod_of_any_or_admin_action(&local_user_view, &mut context.pool()).await?;

  let post_report_view = ReportCombinedViewInternal::read_post_report_for_user(
    &mut context.pool(),
    &local_user_view,
    data.report_id,
  )
  .await?;

  Ok(Json(PostReportResponse { post_report_view }))
}
