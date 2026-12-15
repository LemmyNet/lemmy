use super::utils::delete_old_image;
use actix_web::web::*;
use lemmy_api_utils::{
  context::LemmyContext,
  request::{delete_image_alias, purge_image_from_pictrs},
  utils::is_admin,
};
use lemmy_db_schema::source::{
  community::{Community, CommunityUpdateForm},
  images::LocalImage,
  person::{Person, PersonUpdateForm},
  site::{Site, SiteUpdateForm},
};
use lemmy_db_views_community::api::CommunityIdQuery;
use lemmy_db_views_local_image::api::DeleteImageParams;
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_site::{SiteView, api::SuccessResponse};
use lemmy_diesel_utils::traits::Crud;
use lemmy_utils::error::{LemmyErrorType, LemmyResult};

pub async fn delete_site_icon(
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<SuccessResponse>> {
  let site = SiteView::read_local(&mut context.pool()).await?.site;
  is_admin(&local_user_view)?;

  delete_old_image(&site.icon, &context).await?;

  let form = SiteUpdateForm {
    icon: Some(None),
    ..Default::default()
  };
  Site::update(&mut context.pool(), site.id, &form).await?;

  Ok(Json(SuccessResponse::default()))
}
pub async fn delete_site_banner(
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<SuccessResponse>> {
  let site = SiteView::read_local(&mut context.pool()).await?.site;
  is_admin(&local_user_view)?;

  delete_old_image(&site.banner, &context).await?;

  let form = SiteUpdateForm {
    banner: Some(None),
    ..Default::default()
  };
  Site::update(&mut context.pool(), site.id, &form).await?;

  Ok(Json(SuccessResponse::default()))
}

pub async fn delete_community_icon(
  Json(data): Json<CommunityIdQuery>,
  context: Data<LemmyContext>,
  _local_user_view: LocalUserView,
) -> LemmyResult<Json<SuccessResponse>> {
  let community = Community::read(&mut context.pool(), data.id).await?;

  // Only allow deleting images which were uploaded for this community.
  if let Some(icon) = &community.icon {
    let alias = icon
      .as_str()
      .split('/')
      .next_back()
      .ok_or(LemmyErrorType::NotFound)?;
    LocalImage::validate_by_alias_and_community(&mut context.pool(), alias, community.id).await?;
  }

  delete_old_image(&community.icon, &context).await?;

  let form = CommunityUpdateForm {
    icon: Some(None),
    ..Default::default()
  };
  Community::update(&mut context.pool(), community.id, &form).await?;

  Ok(Json(SuccessResponse::default()))
}

pub async fn delete_community_banner(
  Json(data): Json<CommunityIdQuery>,
  context: Data<LemmyContext>,
  _local_user_view: LocalUserView,
) -> LemmyResult<Json<SuccessResponse>> {
  let community = Community::read(&mut context.pool(), data.id).await?;

  // Only allow deleting images which were uploaded for this community.
  if let Some(banner) = &community.banner {
    let alias = banner
      .as_str()
      .split('/')
      .next_back()
      .ok_or(LemmyErrorType::NotFound)?;
    LocalImage::validate_by_alias_and_community(&mut context.pool(), alias, community.id).await?;
  }

  delete_old_image(&community.banner, &context).await?;

  let form = CommunityUpdateForm {
    banner: Some(None),
    ..Default::default()
  };
  Community::update(&mut context.pool(), community.id, &form).await?;

  Ok(Json(SuccessResponse::default()))
}

pub async fn delete_user_avatar(
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<SuccessResponse>> {
  delete_old_image(&local_user_view.person.avatar, &context).await?;

  let form = PersonUpdateForm {
    avatar: Some(None),
    ..Default::default()
  };
  Person::update(&mut context.pool(), local_user_view.person.id, &form).await?;

  Ok(Json(SuccessResponse::default()))
}

pub async fn delete_user_banner(
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<SuccessResponse>> {
  delete_old_image(&local_user_view.person.banner, &context).await?;

  let form = PersonUpdateForm {
    banner: Some(None),
    ..Default::default()
  };
  Person::update(&mut context.pool(), local_user_view.person.id, &form).await?;

  Ok(Json(SuccessResponse::default()))
}

/// Deletes an image for a specific user.
pub async fn delete_image(
  Json(data): Json<DeleteImageParams>,
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<SuccessResponse>> {
  LocalImage::validate_by_alias_and_user(
    &mut context.pool(),
    &data.filename,
    local_user_view.person.id,
  )
  .await?;

  delete_image_alias(&data.filename, &context).await?;

  Ok(Json(SuccessResponse::default()))
}

/// Deletes any image, only for admins.
pub async fn delete_image_admin(
  Json(data): Json<DeleteImageParams>,
  context: Data<LemmyContext>,
  local_user_view: LocalUserView,
) -> LemmyResult<Json<SuccessResponse>> {
  is_admin(&local_user_view)?;

  // Use purge, since it should remove any other aliases.
  purge_image_from_pictrs(&data.filename, &context).await?;

  Ok(Json(SuccessResponse::default()))
}
