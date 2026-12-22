use actix_web::web::{Data, Json, Query};
use lemmy_api_utils::{context::LemmyContext, utils::check_community_mod_of_any_or_admin_action};
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_report_combined::{
  ReportCombinedViewInternal,
  api::{GetPrivateMessageReport, PrivateMessageReportResponse},
};
use lemmy_utils::error::LemmyResult;

/// Gets a single private message report, for admins only.
pub async fn get_pm_report(
  Query(data): Query<GetPrivateMessageReport>,
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<PrivateMessageReportResponse>> {
  check_community_mod_of_any_or_admin_action(&local_user_view, &mut context.pool()).await?;

  let private_message_report_view =
    ReportCombinedViewInternal::read_private_message_report_for_user(
      &mut context.pool(),
      &local_user_view,
      data.report_id,
    )
    .await?;

  Ok(Json(PrivateMessageReportResponse {
    private_message_report_view,
  }))
}
