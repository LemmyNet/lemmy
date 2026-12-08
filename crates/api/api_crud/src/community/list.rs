use actix_web::web::{Data, Json, Query};
use lemmy_api_utils::{
  context::LemmyContext,
  utils::{check_private_instance, time_range_seconds_with_default},
};
use lemmy_db_views_community::{CommunityView, api::ListCommunities, impls::CommunityQuery};
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_site::SiteView;
use lemmy_diesel_utils::pagination::PagedResponse;
use lemmy_utils::error::LemmyResult;

pub async fn list_communities(
  Query(data): Query<ListCommunities>,
  context: Data<LemmyContext>,
  local_user_view: Option<LocalUserView>,
) -> LemmyResult<Json<PagedResponse<CommunityView>>> {
  let SiteView {
    site, local_site, ..
  } = SiteView::read_local(&mut context.pool()).await?;

  check_private_instance(&local_user_view, &local_site)?;

  let local_user = local_user_view.as_ref().map(|u| &u.local_user);

  // Show nsfw content if param is true, or if content_warning exists
  let show_nsfw = data.show_nsfw.unwrap_or(site.content_warning.is_some());

  let time_range_seconds =
    time_range_seconds_with_default(data.time_range_seconds, local_user, &local_site);

  let ListCommunities {
    type_: listing_type,
    sort,
    limit,
    page_cursor,
    search_term,
    search_title_only,
    multi_community_id,
    ..
  } = data;

  let res = CommunityQuery {
    listing_type,
    show_nsfw: Some(show_nsfw),
    sort,
    time_range_seconds,
    local_user,
    multi_community_id,
    search_term,
    search_title_only,
    page_cursor,
    limit,
  }
  .list(&mut context.pool(), &site, &local_site)
  .await?;

  // Return the jwt
  Ok(Json(res))
}
