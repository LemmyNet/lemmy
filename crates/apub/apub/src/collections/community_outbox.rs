use crate::{
  is_new_instance,
  protocol::collections::group_outbox::{GroupOutbox, GroupOutboxPage},
};
use activitypub_federation::{
  config::Data,
  kinds::collection::{OrderedCollectionPageType, OrderedCollectionType},
  protocol::verification::verify_domains_match,
  traits::{Activity, Collection},
};
use futures::future::join_all;
use lemmy_api_utils::{context::LemmyContext, utils::generate_outbox_url};
use lemmy_apub_activities::{
  activity_lists::AnnouncableActivities,
  protocol::{
    CreateOrUpdateType,
    community::announce::AnnounceActivity,
    create_or_update::page::CreateOrUpdatePage,
  },
};
use lemmy_apub_objects::objects::community::ApubCommunity;
use lemmy_db_schema::utils::FETCH_LIMIT_MAX;
use lemmy_db_schema_file::enums::PostSortType;
use lemmy_db_views_post::{PostView, impls::PostQuery};
use lemmy_db_views_site::SiteView;
use lemmy_diesel_utils::pagination::{PagedResponse, PaginationCursor};
use lemmy_utils::error::{LemmyError, LemmyResult};
use url::Url;

#[derive(Clone, Debug)]
pub(crate) struct ApubCommunityOutbox(());

impl ApubCommunityOutbox {
  /// ActivityPub `OrderedCollectionPage` for `GET /c/{name}/outbox?after={cursor}`.
  ///
  /// `after` is a `PaginationCursor`. The first page is the collection itself (no query).
  pub(crate) async fn read_local_page(
    owner: &ApubCommunity,
    data: &Data<LemmyContext>,
    page: &str,
  ) -> LemmyResult<GroupOutboxPage> {
    let posts = list_outbox_posts(owner, data, Some(PaginationCursor(page.to_owned()))).await?;
    let collection_id = outbox_collection_id(owner)?;
    let next = posts
      .next_page
      .as_ref()
      .map(|cursor| outbox_page_url(&collection_id, "after", &cursor.0));
    let prev = posts
      .prev_page
      .as_ref()
      .map(|cursor| outbox_page_url(&collection_id, "before", &cursor.0));
    let ordered_items = announces_from_posts(posts.items, owner, data).await?;

    Ok(GroupOutboxPage {
      r#type: OrderedCollectionPageType::OrderedCollectionPage,
      id: outbox_page_url(&collection_id, "after", page),
      part_of: collection_id.clone(),
      total_items: owner.posts,
      first: Some(collection_id),
      next,
      prev,
      ordered_items,
    })
  }
}

#[async_trait::async_trait]
impl Collection for ApubCommunityOutbox {
  type Owner = ApubCommunity;
  type DataType = LemmyContext;
  type Kind = GroupOutbox;
  type Error = LemmyError;

  async fn read_local(owner: &Self::Owner, data: &Data<Self::DataType>) -> LemmyResult<Self::Kind> {
    let posts = list_outbox_posts(owner, data, None).await?;
    let ordered_items = announces_from_posts(posts.items, owner, data).await?;
    let id = outbox_collection_id(owner)?;

    Ok(GroupOutbox {
      r#type: OrderedCollectionType::OrderedCollection,
      id: id.clone(),
      total_items: owner.posts,
      // The collection inlines the first page, so `first` is this id, not a `page` query.
      first: Some(id.clone()),
      next: posts
        .next_page
        .as_ref()
        .map(|cursor| outbox_page_url(&id, "after", &cursor.0)),
      ordered_items,
    })
  }

  async fn verify(
    group_outbox: &GroupOutbox,
    expected_domain: &Url,
    _data: &Data<Self::DataType>,
  ) -> LemmyResult<()> {
    verify_domains_match(expected_domain, &group_outbox.id)?;
    Ok(())
  }

  async fn from_json(
    apub: Self::Kind,
    _owner: &Self::Owner,
    data: &Data<Self::DataType>,
  ) -> LemmyResult<Self> {
    // Fetch less posts on new instance to save requests
    let fetch_limit = if is_new_instance(data).await? {
      10
    } else {
      FETCH_LIMIT_MAX
    };
    let mut outbox_activities = apub.ordered_items;
    if outbox_activities.len() > fetch_limit {
      outbox_activities = outbox_activities
        .get(0..(fetch_limit))
        .unwrap_or_default()
        .to_vec();
    }

    // We intentionally ignore errors here. This is because the outbox might contain posts from old
    // Lemmy versions, or from other software which we cant parse. In that case, we simply skip the
    // item and only parse the ones that work.
    // process items in parallel, to avoid long delay from fetch_site_metadata() and other
    // processing
    join_all(outbox_activities.into_iter().map(|activity| {
      async move {
        // Receiving announce requires at least one local community follower for anti spam purposes.
        // This won't be the case for newly fetched communities, so we extract the inner activity
        // and handle it directly to bypass this check.
        let inner = activity
          .object
          .dereference(data)
          .await
          .map(TryInto::try_into);
        if let Ok(Ok(AnnouncableActivities::CreateOrUpdatePost(inner))) = inner {
          let verify = inner.verify(data).await;
          if verify.is_ok() {
            inner.receive(data).await.ok();
          }
        }
      }
    }))
    .await;

    // This return value is unused, so just set an empty vec
    Ok(ApubCommunityOutbox(()))
  }
}

fn outbox_collection_id(owner: &ApubCommunity) -> LemmyResult<Url> {
  Ok(generate_outbox_url(&owner.ap_id)?.into())
}

fn outbox_page_url(collection_id: &Url, direction: &str, cursor: &str) -> Url {
  let mut url = collection_id.clone();
  url.query_pairs_mut().append_pair(direction, cursor);
  url
}

async fn list_outbox_posts(
  owner: &ApubCommunity,
  data: &Data<LemmyContext>,
  page_cursor: Option<PaginationCursor>,
) -> LemmyResult<PagedResponse<PostView>> {
  let site_view = SiteView::read_local(&mut data.pool()).await?;

  // `PostSortType::New` is already reverse chronological (newest first). Do not re-sort
  // after the query: pagination cursors are tied to SQL order.
  Box::pin(
    PostQuery {
      community_id: Some(owner.id),
      sort: Some(PostSortType::New),
      limit: Some(FETCH_LIMIT_MAX.try_into()?),
      page_cursor,
      ..Default::default()
    }
    .list(&mut data.pool(), &site_view.site, &site_view.local_site),
  )
  .await
}

async fn announces_from_posts(
  post_views: Vec<PostView>,
  owner: &ApubCommunity,
  data: &Data<LemmyContext>,
) -> LemmyResult<Vec<AnnounceActivity>> {
  let mut ordered_items = vec![];
  for post_view in post_views {
    // ignore errors, in particular if post creator was deleted
    if let Ok(create) = CreateOrUpdatePage::new(
      post_view.post.into(),
      &post_view.creator.into(),
      owner,
      CreateOrUpdateType::Create,
      data,
    )
    .await
    {
      let announcable = AnnouncableActivities::CreateOrUpdatePost(create.clone());
      // create id is like https://lemmy.example.com/activities/create/{UUID}
      if let Ok(announce) =
        AnnounceActivity::new(announcable.try_into()?, owner, Some(create.id()), data)
      {
        ordered_items.push(announce);
      }
    }
  }
  Ok(ordered_items)
}
