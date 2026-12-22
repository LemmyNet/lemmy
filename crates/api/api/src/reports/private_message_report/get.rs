use actix_web::web::{Data, Json, Query};
use lemmy_api_utils::{context::LemmyContext, utils::check_community_mod_of_any_or_admin_action};
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_report_combined::{
  ReportCombinedView,
  api::{GetPrivateMessageReport, PrivateMessageReportResponse},
  impls::{ReportCombinedQuery, ReportIdFilter},
};
use lemmy_utils::error::{LemmyErrorType, LemmyResult};

/// Gets a single private message report, for admins only.
///
/// Uses the same check and the same query as `list_reports`, filtered to this id. A report the
/// user may not see gives the same error as one that doesn't exist.
pub async fn get_pm_report(
  Query(data): Query<GetPrivateMessageReport>,
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<PrivateMessageReportResponse>> {
  check_community_mod_of_any_or_admin_action(&local_user_view, &mut context.pool()).await?;

  let report = ReportCombinedQuery::read(
    &mut context.pool(),
    &local_user_view,
    ReportIdFilter::PrivateMessage(data.report_id),
  )
  .await?;
  let ReportCombinedView::PrivateMessage(private_message_report_view) = report else {
    return Err(LemmyErrorType::NotFound.into());
  };

  Ok(Json(PrivateMessageReportResponse {
    private_message_report_view,
  }))
}
