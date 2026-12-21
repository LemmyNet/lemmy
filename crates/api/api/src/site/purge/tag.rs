use activitypub_federation::config::Data;
use actix_web::web::Json;
use lemmy_api_utils::{
  context::LemmyContext,
  send_activity::{ActivityChannel, SendActivityData},
  utils::check_community_mod_action,
};
use lemmy_db_schema::source::{community::Community, community_tag::CommunityTag};
use lemmy_db_views_community::api::PurgeTag;
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_site::api::SuccessResponse;
use lemmy_diesel_utils::traits::Crud;
use lemmy_utils::error::LemmyResult;

pub async fn purge_tag(
  Json(data): Json<PurgeTag>,
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<SuccessResponse>> {
  let pool = &mut context.pool();
  let tag = CommunityTag::read(pool, data.tag_id).await?;
  let community = Community::read(pool, tag.community_id).await?;

  // Verify that only mods can purge tags
  check_community_mod_action(&local_user_view, &community, false, pool).await?;

  CommunityTag::delete(pool, data.tag_id).await?;

  ActivityChannel::submit_activity(
    SendActivityData::UpdateCommunity(local_user_view.person.clone(), community),
    &context,
  )?;

  Ok(Json(SuccessResponse::default()))
}
