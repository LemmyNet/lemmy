use crate::{
  objects::instance::fetch_instance_actor_for_object,
  protocol::{group::Group, tags::ApubCommunityTag},
  utils::{
    functions::{
      GetActorType,
      check_apub_id_valid_with_strictness,
      community_visibility,
      read_from_string_or_source_opt,
      verify_domains_match_opt,
    },
    markdown_links::markdown_rewrite_remote_links_opt,
    protocol::{AttributedTo, ImageObject, LanguageTag, Source},
  },
};
use activitypub_federation::{
  config::Data,
  kinds::actor::GroupType,
  protocol::{values::MediaTypeHtml, verification::verify_domains_match},
  traits::{Actor, Object},
};
use chrono::{DateTime, Utc};
use lemmy_api_utils::{
  context::LemmyContext,
  utils::{
    check_nsfw_allowed,
    generate_featured_url,
    generate_moderators_url,
    generate_outbox_url,
    process_markdown_opt,
    proxy_image_link_opt_apub,
    slur_regex,
  },
};
use lemmy_db_schema::{
  source::{
    actor_language::CommunityLanguage,
    community::{Community, CommunityUpdateForm, CommunityUpsertForm},
    community_tag::CommunityTag,
  },
  traits::ApubActor,
};
use lemmy_db_schema_file::enums::{ActorType, CommunityVisibility};
use lemmy_db_views_site::SiteView;
use lemmy_diesel_utils::{sensitive::SensitiveString, traits::Crud};
use lemmy_utils::{
  error::{LemmyError, LemmyResult},
  utils::{
    markdown::markdown_to_html,
    slurs::remove_slurs,
    validation::{DISPLAY_NAME_MAX_LENGTH, SITE_SUMMARY_MAX_LENGTH, truncate_for_db},
  },
};
use regex::RegexSet;
use std::{ops::Deref, sync::OnceLock};
use url::Url;

#[expect(clippy::type_complexity)]
pub static FETCH_COMMUNITY_COLLECTIONS: OnceLock<
  fn(ApubCommunity, Group, Data<LemmyContext>) -> (),
> = OnceLock::new();

#[derive(Clone, Debug)]
pub struct ApubCommunity(pub Community);

impl Deref for ApubCommunity {
  type Target = Community;
  fn deref(&self) -> &Self::Target {
    &self.0
  }
}

impl From<Community> for ApubCommunity {
  fn from(c: Community) -> Self {
    ApubCommunity(c)
  }
}

#[async_trait::async_trait]
impl Object for ApubCommunity {
  type DataType = LemmyContext;
  type Kind = Group;
  type Error = LemmyError;

  fn id(&self) -> &Url {
    self.ap_id.inner()
  }

  fn last_refreshed_at(&self) -> Option<DateTime<Utc>> {
    Some(self.last_refreshed_at)
  }

  async fn read_from_id(
    object_id: Url,
    context: &Data<Self::DataType>,
  ) -> LemmyResult<Option<Self>> {
    Ok(
      Community::read_from_apub_id(&mut context.pool(), &object_id.into())
        .await?
        .map(Into::into),
    )
  }

  async fn delete(&self, context: &Data<Self::DataType>) -> LemmyResult<()> {
    let form = CommunityUpdateForm {
      deleted: Some(true),
      ..Default::default()
    };
    Community::update(&mut context.pool(), self.id, &form).await?;
    Ok(())
  }

  fn is_deleted(&self) -> bool {
    self.removed || self.deleted
  }

  async fn into_json(self, data: &Data<Self::DataType>) -> LemmyResult<Group> {
    let community_id = self.id;
    let langs = CommunityLanguage::read(&mut data.pool(), community_id).await?;
    let language = LanguageTag::new_multiple(langs, &mut data.pool()).await?;
    let community_tags = CommunityTag::read_for_community(&mut data.pool(), community_id).await?;
    let group = Group {
      kind: GroupType::Group,
      id: self.id().clone().into(),
      preferred_username: self.name.clone(),
      name: self.title.clone(),
      summary: self.sidebar.as_ref().map(|d| markdown_to_html(d)),
      source: self.sidebar.clone().map(Source::new),
      description: self.summary.clone(),
      media_type: self.sidebar.as_ref().map(|_| MediaTypeHtml::Html),
      icon: self.icon.clone().map(ImageObject::new),
      image: self.banner.clone().map(ImageObject::new),
      sensitive: Some(self.nsfw),
      featured: Some(generate_featured_url(&self.ap_id)?.into()),
      inbox: self.inbox_url.clone().into(),
      outbox: generate_outbox_url(&self.ap_id)?.into(),
      followers: self.followers_url.clone().map(Into::into),
      endpoints: None,
      public_key: self.public_key(),
      language,
      published: Some(self.published_at),
      updated: self.updated_at,
      posting_restricted_to_mods: Some(self.posting_restricted_to_mods),
      attributed_to: Some(AttributedTo::Lemmy(
        generate_moderators_url(&self.ap_id)?.into(),
      )),
      manually_approves_followers: Some(self.visibility == CommunityVisibility::Private),
      discoverable: Some(self.visibility != CommunityVisibility::Unlisted),
      indexable: Some(self.visibility.can_view_without_login()),
      tag: community_tags
        .into_iter()
        .map(ApubCommunityTag::to_json)
        .collect(),
      post_upvotes: Some(self.post_upvotes),
      post_downvotes: Some(self.post_downvotes),
      comment_upvotes: Some(self.comment_upvotes),
      comment_downvotes: Some(self.comment_downvotes),
    };
    Ok(group)
  }

  async fn verify(
    group: &Group,
    expected_domain: &Url,
    context: &Data<Self::DataType>,
  ) -> LemmyResult<()> {
    check_apub_id_valid_with_strictness(group.id.inner(), true, context).await?;
    verify_domains_match(expected_domain, group.id.inner())?;
    verify_domains_match(group.id.inner(), &group.outbox)?;
    verify_domains_match(group.id.inner(), &group.inbox)?;
    verify_domains_match(group.id.inner(), &group.public_key.owner)?;
    verify_domains_match_opt(group.id.inner(), &group.followers)?;
    verify_domains_match_opt(group.id.inner(), &group.featured)?;
    verify_domains_match_opt(
      group.id.inner(),
      &group
        .attributed_to
        .clone()
        .and_then(AttributedTo::url)
        .map(Into::into),
    )?;
    verify_domains_match_opt(group.id.inner(), &group.featured)?;

    // Doesnt call verify_is_remote_object() because the community might be edited by a
    // remote mod. This is safe as we validate `expected_domain`.
    Ok(())
  }

  /// Converts a `Group` to `Community`, inserts it into the database and updates moderators.
  async fn from_json(group: Group, context: &Data<Self::DataType>) -> LemmyResult<ApubCommunity> {
    let local_site = SiteView::read_local(&mut context.pool()).await?.local_site;
    let instance_id = fetch_instance_actor_for_object(&group.id, context).await?;

    let slur_regex = slur_regex(context).await?;
    // Use empty regex so that url blocklist doesnt prevent community federation.
    let url_blocklist = RegexSet::empty();

    let sidebar = read_from_string_or_source_opt(&group.summary, &None, &group.source);
    let sidebar =
      process_markdown_opt(&sidebar, &slur_regex, &url_blocklist, &local_site, context).await?;
    let sidebar = markdown_rewrite_remote_links_opt(sidebar, context).await;

    let visibility = Some(community_visibility(&group));

    let summary = group
      .description
      .clone()
      .as_deref()
      .map(|s| truncate_for_db(s, SITE_SUMMARY_MAX_LENGTH))
      .map(|s| remove_slurs(&s, &slur_regex));

    let name = group.preferred_username.clone();
    let title = group
      .name
      .as_ref()
      .map(|n| remove_slurs(n, &slur_regex))
      .map(|s| truncate_for_db(&s, DISPLAY_NAME_MAX_LENGTH));

    // If NSFW is not allowed, then remove NSFW communities
    let removed = check_nsfw_allowed(group.sensitive, Some(&local_site))
      .err()
      .map(|_| true);

    let local = group.id.is_local(context);

    // Don't let a remote instance overwrite any of these fields.
    let (followers_url, inbox_url, moderators_url, featured_url, icon, banner) = if local {
      (None, None, None, None, None, None)
    } else {
      (
        Some(group.followers.clone().map(Into::into)),
        Some(
          group
            .endpoints
            .clone()
            .map(|e| e.shared_inbox)
            .unwrap_or(group.inbox.clone())
            .into(),
        ),
        Some(group.attributed_to.clone().and_then(AttributedTo::url)),
        Some(group.featured.clone().map(Into::into)),
        Some(
          proxy_image_link_opt_apub(group.icon.clone().map(|i| i.url), &local_site, context)
            .await?,
        ),
        Some(
          proxy_image_link_opt_apub(group.image.clone().map(|i| i.url), &local_site, context)
            .await?,
        ),
      )
    };

    let form = CommunityUpsertForm {
      published_at: group.published,
      updated_at: Some(group.updated),
      deleted: Some(false),
      nsfw: Some(group.sensitive.unwrap_or(false)),
      ap_id: Some(group.id.clone().into()),
      // May be a local community which is updated by remote mod.
      local: Some(local),
      local_removed: None,
      last_refreshed_at: Some(Utc::now()),
      icon,
      banner,
      sidebar: Some(sidebar),
      removed,
      summary: Some(summary),
      posting_restricted_to_mods: group.posting_restricted_to_mods,
      title: Some(title),
      visibility,
      post_upvotes: Some(group.post_upvotes.unwrap_or_default()),
      post_downvotes: Some(group.post_downvotes.unwrap_or_default()),
      comment_upvotes: Some(group.comment_upvotes.unwrap_or_default()),
      comment_downvotes: Some(group.comment_downvotes.unwrap_or_default()),
      instance_id,
      name,
      followers_url,
      inbox_url,
      moderators_url,
      featured_url,
      public_key: group.public_key.public_key_pem.clone(),
      private_key: None,
    };

    let languages =
      LanguageTag::to_language_id_multiple(group.language.clone(), &mut context.pool()).await?;

    let timestamp = group.updated.or(group.published).unwrap_or_else(Utc::now);
    let community = Community::upsert_apub(&mut context.pool(), timestamp, &form).await?;
    CommunityLanguage::update(&mut context.pool(), languages, community.id).await?;

    let new_tags = group
      .tag
      .iter()
      .map(|t| t.to_insert_form(community.id))
      .collect();
    let existing_tags = CommunityTag::read_for_community(&mut context.pool(), community.id).await?;
    CommunityTag::update_many(&mut context.pool(), new_tags, existing_tags).await?;

    let community: ApubCommunity = community.into();

    // These collections are not necessary for Lemmy to work, so ignore errors. Reset request count
    // to avoid fetch errors, as it needs to fetch a lot of extra data.
    if let Some(fetch_fn) = FETCH_COMMUNITY_COLLECTIONS.get() {
      fetch_fn(
        community.clone(),
        group.clone(),
        context.reset_request_count(),
      );
    }

    Ok(community)
  }
}

impl Actor for ApubCommunity {
  fn public_key_pem(&self) -> &str {
    &self.public_key
  }

  fn private_key_pem(&self) -> Option<String> {
    self.private_key.clone().map(SensitiveString::into_inner)
  }

  fn inbox(&self) -> Url {
    self.inbox_url.clone().into()
  }

  fn shared_inbox(&self) -> Option<Url> {
    None
  }
}

impl GetActorType for ApubCommunity {
  fn actor_type(&self) -> ActorType {
    ActorType::Community
  }
}

#[cfg(test)]
pub(crate) mod tests {
  use super::*;
  use crate::utils::test::{parse_lemmy_community, parse_lemmy_instance};
  use lemmy_db_schema::{source::instance::Instance, test_data::TestData};
  use pretty_assertions::assert_eq;
  use serial_test::serial;

  #[tokio::test]
  #[serial]
  async fn test_parse_lemmy_community() -> LemmyResult<()> {
    let context = LemmyContext::init_test_context().await;
    let test_data = TestData::create(&mut context.pool()).await?;
    parse_lemmy_instance(&context).await?;
    let community = parse_lemmy_community(&context).await?;

    assert_eq!(community.title, Some("Ten Forward".to_string()));
    assert!(!community.local);

    // Test the sidebar and description
    assert_eq!(
      community.sidebar.as_ref().map(std::string::String::len),
      Some(63)
    );
    assert_eq!(
      community.summary.as_ref().map(std::string::String::len),
      Some(29)
    );

    let group = community.into_json(&context).await?;
    assert_eq!(group.discoverable, Some(true));
    assert_eq!(group.indexable, Some(true));

    Instance::delete_all(&mut context.pool()).await?;
    test_data.delete(&mut context.pool()).await?;
    Ok(())
  }
}
