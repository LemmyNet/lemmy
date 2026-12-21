use super::protocol::Source;
use crate::{
  objects::{community::ApubCommunity, instance::ApubSite, person::ApubPerson},
  protocol::{group::Group, page::Attachment},
  utils::check_is_mod_or_admin,
};
use activitypub_federation::{
  config::Data,
  fetch::object_id::ObjectId,
  kinds::public,
  protocol::{values::MediaTypeMarkdownOrHtml, verification::verify_domains_match},
};
use chrono::{DateTime, Utc};
use either::Either;
use lemmy_api_utils::context::LemmyContext;
use lemmy_db_schema::source::{
  community::Community,
  instance::{Instance, InstanceActions},
  local_site::LocalSite,
};
use lemmy_db_schema_file::enums::{ActorType, CommunityVisibility};
use lemmy_db_views_community_follower_approval::PendingFollowerView;
use lemmy_db_views_community_moderator::CommunityPersonBanView;
use lemmy_db_views_site::SiteView;
use lemmy_diesel_utils::connection::DbPool;
use lemmy_utils::{
  CacheLock,
  build_long_cache,
  error::{LemmyError, LemmyResult, UntranslatedError},
};
use std::sync::{Arc, LazyLock};
use url::Url;

pub fn read_from_string_or_source(
  content: &str,
  media_type: &Option<MediaTypeMarkdownOrHtml>,
  source: &Option<Source>,
) -> String {
  if let Some(s) = source {
    // markdown sent by lemmy in source field
    s.content.clone()
  } else if media_type == &Some(MediaTypeMarkdownOrHtml::Markdown) {
    // markdown sent by peertube in content field
    content.to_string()
  } else {
    // otherwise, convert content html to markdown
    html_to_markdown_rs::convert(content, None)
      .unwrap_or_default()
      .content
      .unwrap_or_default()
  }
}

pub fn read_from_string_or_source_opt(
  content: &Option<String>,
  media_type: &Option<MediaTypeMarkdownOrHtml>,
  source: &Option<Source>,
) -> Option<String> {
  content
    .as_ref()
    .map(|content| read_from_string_or_source(content, media_type, source))
}

#[derive(Clone, Debug)]
pub struct LocalSiteData {
  local_site: Option<LocalSite>,
  allowed_instances: Vec<Instance>,
  blocked_instances: Vec<Instance>,
}

pub async fn local_site_data_cached(pool: &mut DbPool<'_>) -> LemmyResult<Arc<LocalSiteData>> {
  // All incoming and outgoing federation actions read the blocklist/allowlist and slur filters
  // multiple times. This causes a huge number of database reads if we hit the db directly. So we
  // cache these values for a short time, which will already make a huge difference and ensures that
  // changes take effect quickly.
  static CACHE: CacheLock<Arc<LocalSiteData>> = LazyLock::new(build_long_cache);
  Ok(
    Box::pin(CACHE
      .try_get_with((), async {
        let (local_site, allowed_instances, blocked_instances) =
          lemmy_diesel_utils::try_join_with_pool!(pool => (
            // LocalSite may be missing
            |pool| async {
              Ok(SiteView::read_local(pool).await.ok().map(|s| s.local_site))
            },
            Instance::allowlist,
            Instance::blocklist
          ))?;

        Ok::<_, LemmyError>(Arc::new(LocalSiteData {
          local_site,
          allowed_instances,
          blocked_instances,
        }))
      }))
      .await.map_err(|e| anyhow::anyhow!("err getting activity: {e:?}"))?
  )
}

pub async fn check_apub_id_valid_with_strictness(
  apub_id: &Url,
  is_strict: bool,
  context: &LemmyContext,
) -> LemmyResult<()> {
  let domain = apub_id
    .domain()
    .ok_or(UntranslatedError::UrlWithoutDomain)?
    .to_string();
  let local_instance = context.settings().get_hostname_without_port()?;
  if domain == local_instance {
    return Ok(());
  }

  let local_site_data = local_site_data_cached(&mut context.pool()).await?;
  check_apub_id_valid(apub_id, &local_site_data)?;

  // Only check allowlist if this is a community, and there are instances in the allowlist
  if is_strict && !local_site_data.allowed_instances.is_empty() {
    // need to allow this explicitly because apub receive might contain objects from our local
    // instance.
    let is_allowed_or_local = local_site_data
      .allowed_instances
      .iter()
      .map(|i| i.domain.clone())
      .chain([local_instance])
      .any(|x| x == domain);

    if !is_allowed_or_local {
      return Err(UntranslatedError::FederationDisabledByStrictAllowList.into());
    }
  }
  Ok(())
}

/// A wrapper function for verify_domains_match to handle optionals.
pub fn verify_domains_match_opt(
  a: &Url,
  b: &Option<Url>,
) -> Result<(), activitypub_federation::error::Error> {
  if let Some(b) = &b {
    verify_domains_match(a, b)
  } else {
    Ok(())
  }
}

/// Checks if the ID is allowed for sending or receiving.
///
/// In particular, it checks for:
/// - federation being enabled (if its disabled, only local URLs are allowed)
/// - the correct scheme (either http or https)
/// - URL being in the allowlist (if it is active)
/// - URL not being in the blocklist (if it is active)
pub fn check_apub_id_valid(apub_id: &Url, local_site_data: &LocalSiteData) -> LemmyResult<()> {
  let domain = apub_id
    .domain()
    .ok_or(UntranslatedError::UrlWithoutDomain)?
    .to_string();

  if !local_site_data
    .local_site
    .as_ref()
    .map(|l| l.federation_enabled)
    .unwrap_or(true)
  {
    return Err(UntranslatedError::FederationDisabled.into());
  }

  if local_site_data
    .blocked_instances
    .iter()
    .any(|i| domain.to_lowercase().eq(&i.domain.to_lowercase()))
  {
    return Err(UntranslatedError::DomainBlocked(domain.clone()).into());
  }

  // Only check this if there are instances in the allowlist
  if !local_site_data.allowed_instances.is_empty()
    && !local_site_data
      .allowed_instances
      .iter()
      .any(|i| domain.to_lowercase().eq(&i.domain.to_lowercase()))
  {
    return Err(UntranslatedError::DomainNotInAllowList(domain).into());
  }

  Ok(())
}

pub trait GetActorType {
  fn actor_type(&self) -> ActorType;
}

impl<L: GetActorType, R: GetActorType> GetActorType for either::Either<L, R> {
  fn actor_type(&self) -> ActorType {
    match self {
      Either::Right(r) => r.actor_type(),
      Either::Left(l) => l.actor_type(),
    }
  }
}

/// Marks object as public only if the community is public
pub fn generate_to(community: &Community) -> LemmyResult<Vec<Url>> {
  let ap_id = community.ap_id.clone().into();
  if community.visibility == CommunityVisibility::Public {
    Ok(vec![ap_id, public()])
  } else {
    Ok(vec![
      ap_id.clone(),
      Url::parse(&format!("{}/followers", ap_id))?,
    ])
  }
}

/// Fetches the person and community to verify their type, then checks if person is banned from site
/// or community.
pub async fn verify_person_in_community(
  person_id: &ObjectId<ApubPerson>,
  community: &ApubCommunity,
  context: &Data<LemmyContext>,
) -> LemmyResult<()> {
  let person = person_id.dereference(context).await?;
  InstanceActions::check_ban(&mut context.pool(), person.id, person.instance_id).await?;
  CommunityPersonBanView::check(&mut context.pool(), person.id, community.id).await?;
  if community.0.local {
    PendingFollowerView::check_private_community_action(
      &mut context.pool(),
      person.id,
      &community.0,
    )
    .await?;
  }
  Ok(())
}

/// Fetches the person and community or site to verify their type, then checks if person is banned
/// from local site or community.
pub async fn verify_person_in_site_or_community(
  person_id: &ObjectId<ApubPerson>,
  site_or_community: &Either<ApubSite, ApubCommunity>,
  context: &Data<LemmyContext>,
) -> LemmyResult<()> {
  let person = person_id.dereference(context).await?;
  InstanceActions::check_ban(&mut context.pool(), person.id, person.instance_id).await?;
  if let Either::Right(community) = site_or_community {
    let person_id = person.id;
    let community_id = community.id;
    CommunityPersonBanView::check(&mut context.pool(), person_id, community_id).await?;
  }
  Ok(())
}

pub fn verify_is_public(to: &[Url], cc: &[Url]) -> LemmyResult<()> {
  if ![to, cc].iter().any(|set| set.contains(&public())) {
    Err(UntranslatedError::ObjectIsNotPublic.into())
  } else {
    Ok(())
  }
}

/// Returns an error if object visibility doesnt match community visibility
/// (ie content in private community must also be private).
pub fn verify_visibility(to: &[Url], cc: &[Url], community: &ApubCommunity) -> LemmyResult<()> {
  use CommunityVisibility::*;
  let object_is_public = [to, cc].iter().any(|set| set.contains(&public()));
  match community.visibility {
    Public | Unlisted if !object_is_public => Err(UntranslatedError::ObjectIsNotPublic.into()),
    Private if object_is_public => Err(UntranslatedError::ObjectIsNotPrivate.into()),
    _ => Ok(()),
  }
}

pub async fn append_attachments_to_content(
  content: String,
  attachments: &[Attachment],
  context: &Data<LemmyContext>,
) -> String {
  let mut content = content;
  // Don't modify if there's no attachments
  if !attachments.is_empty() {
    content.push('\n');
    for attachment in attachments {
      // fep-8967 puts links in the attachments collection to federate metadata,
      // so we don't append them to avoid duplicating links:
      // https://fediverse.codeberg.page/fep/fep/8967/
      if content.contains(attachment.clone().url().as_str()) {
        continue;
      }

      if let Ok(attachment) = attachment.as_markdown(context).await {
        content.push('\n');
        content.push_str(&attachment);
      }
    }
  }

  content
}

pub async fn append_attachments_to_content_opt(
  content: Option<String>,
  attachments: &[Attachment],
  context: &Data<LemmyContext>,
) -> Option<String> {
  let content =
    append_attachments_to_content(content.unwrap_or_default(), attachments, context).await;
  Some(content).filter(|s| !s.is_empty())
}

pub fn community_visibility(group: &Group) -> CommunityVisibility {
  if group.manually_approves_followers.unwrap_or_default() {
    CommunityVisibility::Private
  } else if !group.discoverable.unwrap_or(true) {
    CommunityVisibility::Unlisted
  } else {
    CommunityVisibility::Public
  }
}

/// Format context url for a post or comment. Returns plain string for simplicity.
pub fn context_url(id: &Url) -> String {
  format!("{id}/context")
}

/// Verify that mod action in community was performed by a moderator. Also checks that the moderator
/// doesn't have a community ban.
///
/// Do not call together with `verify_person_in_community()`.
/// Moderators with site ban are allowed, see https://github.com/LemmyNet/lemmy/issues/4409
///
/// * `mod_id` - Activitypub ID of the mod or admin who performed the action
/// * `object_id` - Activitypub ID of the actor or object that is being moderated
/// * `community` - The community inside which moderation is happening
pub async fn verify_mod_action(
  mod_id: &ObjectId<ApubPerson>,
  object_id: &Url,
  community: &Community,
  context: &Data<LemmyContext>,
) -> LemmyResult<()> {
  // Mod action comes from the same instance as the community, or same instance as the object
  // creator. We trust that the origin instance performed necessary permission checks.
  // https://codeberg.org/fediverse/fep/src/branch/main/fep/fe34/fep-fe34.md
  if mod_id.inner().domain() == community.ap_id.domain()
    || mod_id.inner().domain() == object_id.domain()
  {
    return Ok(());
  }

  let mod_ = mod_id.dereference(context).await?;
  check_is_mod_or_admin(&mut context.pool(), mod_.id, community.id).await?;
  CommunityPersonBanView::check(&mut context.pool(), mod_.id, community.id).await?;
  Ok(())
}

/// Stricter variant of `verify_mod_action` for activities which modify community settings or
/// moderator membership. Only trusts the community's own instance.
pub async fn verify_mod_action_strict(
  mod_id: &ObjectId<ApubPerson>,
  community: &Community,
  context: &Data<LemmyContext>,
) -> LemmyResult<()> {
  if mod_id.inner().domain() == community.ap_id.domain() {
    return Ok(());
  }

  let mod_ = mod_id.dereference(context).await?;
  check_is_mod_or_admin(&mut context.pool(), mod_.id, community.id).await?;
  CommunityPersonBanView::check(&mut context.pool(), mod_.id, community.id).await?;
  Ok(())
}

/// Timestamp for upserting federated objects. Future timestamps are clamped to now, otherwise
/// they would permanently block subsequent updates.
pub fn apub_timestamp_or_now(
  published: Option<DateTime<Utc>>,
  updated: Option<DateTime<Utc>>,
) -> DateTime<Utc> {
  updated
    .or(published)
    .filter(|t| *t <= Utc::now())
    .unwrap_or_else(Utc::now)
}
