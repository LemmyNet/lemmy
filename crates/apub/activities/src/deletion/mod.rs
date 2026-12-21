use crate::{
  activity_lists::AnnouncableActivities,
  community::send_activity_in_community,
  protocol::deletion::{delete::Delete, undo_delete::UndoDelete},
  send_lemmy_activity,
  verify_person,
};
use activitypub_federation::{
  config::Data,
  fetch::object_id::ObjectId,
  kinds::public,
  protocol::verification::verify_domains_match,
  traits::{Actor, Object},
};
use lemmy_api_utils::{
  context::LemmyContext,
  plugins::{plugin_hook_after, plugin_hook_before},
  utils::{check_community_deleted_removed, is_top_mod_person, purge_user_account},
};
use lemmy_apub_objects::{
  objects::{
    comment::ApubComment,
    community::ApubCommunity,
    person::ApubPerson,
    post::ApubPost,
    private_message::ApubPrivateMessage,
  },
  utils::{
    functions::{
      generate_to,
      verify_is_public,
      verify_mod_action,
      verify_person_in_community,
      verify_visibility,
    },
    protocol::InCommunity,
  },
};
use lemmy_db_schema::source::{
  activity::ActivitySendTargets,
  comment::{Comment, CommentUpdateForm},
  community::{Community, CommunityUpdateForm},
  person::Person,
  post::{Post, PostUpdateForm},
  private_message::{PrivateMessage as DbPrivateMessage, PrivateMessageUpdateForm},
};
use lemmy_db_schema_file::enums::CommunityVisibility;
use lemmy_db_views_community_moderator::CommunityModeratorView;
use lemmy_db_views_site::{SiteView, api::DeleteUserForm};
use lemmy_diesel_utils::traits::Crud;
use lemmy_utils::{error::LemmyResult, spawn_try_task};
use std::ops::Deref;
use url::Url;

pub mod delete;
pub mod undo_delete;

/// Parameter `reason` being set indicates that this is a removal by a mod. If its unset, this
/// action was done by a normal user.
pub(crate) async fn send_apub_delete_in_community(
  actor: Person,
  mut community: Community,
  object: DeletableObjects,
  reason: Option<String>,
  deleted: bool,
  with_replies: Option<bool>,
  context: &Data<LemmyContext>,
) -> LemmyResult<()> {
  // Bypass visibility check for sending this activity type
  community.visibility = CommunityVisibility::Public;

  let actor = ApubPerson::from(actor);
  let is_mod_action = reason.is_some();
  let to = generate_to(&community)?;
  let activity = if deleted {
    let delete = Delete::new(
      &actor,
      object,
      to,
      Some(&community),
      reason,
      with_replies,
      context,
    )?;
    AnnouncableActivities::Delete(delete)
  } else {
    let undo = UndoDelete::new(
      &actor,
      object,
      to,
      Some(&community),
      reason,
      with_replies,
      context,
    )?;
    AnnouncableActivities::UndoDelete(undo)
  };

  send_activity_in_community(
    activity,
    &actor,
    &community.into(),
    ActivitySendTargets::empty(),
    is_mod_action,
    context,
  )
  .await
}

pub(crate) async fn send_apub_delete_private_message(
  actor: &ApubPerson,
  pm: DbPrivateMessage,
  deleted: bool,
  context: Data<LemmyContext>,
) -> LemmyResult<()> {
  let recipient_id = pm.recipient_id;
  let recipient: ApubPerson = Person::read(&mut context.pool(), recipient_id)
    .await?
    .into();

  let deletable = DeletableObjects::PrivateMessage(pm.into());
  let inbox = ActivitySendTargets::to_inbox(recipient.shared_inbox_or_inbox());
  if deleted {
    let delete: Delete = Delete::new(
      actor,
      deletable,
      vec![recipient.id().clone()],
      None,
      None,
      None,
      &context,
    )?;
    send_lemmy_activity(&context, delete, actor, inbox, true).await?;
  } else {
    let undo = UndoDelete::new(
      actor,
      deletable,
      vec![recipient.id().clone()],
      None,
      None,
      None,
      &context,
    )?;
    send_lemmy_activity(&context, undo, actor, inbox, true).await?;
  };
  Ok(())
}

pub async fn send_apub_delete_user(
  person: Person,
  remove_data: bool,
  context: Data<LemmyContext>,
) -> LemmyResult<()> {
  let person: ApubPerson = person.into();

  let deletable = DeletableObjects::Person(person.clone());
  let mut delete: Delete = Delete::new(
    &person,
    deletable,
    vec![public()],
    None,
    None,
    None,
    &context,
  )?;
  delete.remove_data = Some(remove_data);

  let inboxes = ActivitySendTargets::to_all_instances();

  send_lemmy_activity(&context, delete, &person, inboxes, true).await?;
  Ok(())
}

pub enum DeletableObjects {
  Community(ApubCommunity),
  Person(ApubPerson),
  Comment(ApubComment),
  Post(ApubPost),
  PrivateMessage(ApubPrivateMessage),
}

impl DeletableObjects {
  pub(crate) async fn read_from_db(
    ap_id: &Url,
    context: &Data<LemmyContext>,
  ) -> LemmyResult<DeletableObjects> {
    if let Some(c) = ApubCommunity::read_from_id(ap_id.clone(), context).await? {
      return Ok(DeletableObjects::Community(c));
    }
    if let Some(p) = ApubPerson::read_from_id(ap_id.clone(), context).await? {
      return Ok(DeletableObjects::Person(p));
    }
    if let Some(p) = ApubPost::read_from_id(ap_id.clone(), context).await? {
      return Ok(DeletableObjects::Post(p));
    }
    if let Some(c) = ApubComment::read_from_id(ap_id.clone(), context).await? {
      return Ok(DeletableObjects::Comment(c));
    }
    if let Some(p) = ApubPrivateMessage::read_from_id(ap_id.clone(), context).await? {
      return Ok(DeletableObjects::PrivateMessage(p));
    }
    Err(diesel::NotFound.into())
  }

  pub(crate) fn id(&self) -> &Url {
    match self {
      DeletableObjects::Community(c) => c.id(),
      DeletableObjects::Person(p) => p.id(),
      DeletableObjects::Comment(c) => c.ap_id.inner(),
      DeletableObjects::Post(p) => p.ap_id.inner(),
      DeletableObjects::PrivateMessage(p) => p.ap_id.inner(),
    }
  }
}

pub(crate) async fn verify_delete_activity(
  activity: &Delete,
  is_mod_action: bool,
  context: &Data<LemmyContext>,
) -> LemmyResult<()> {
  let object = DeletableObjects::read_from_db(activity.object.id(), context).await?;
  match object {
    DeletableObjects::Community(community) => {
      verify_visibility(&activity.to, &[], &community)?;

      // community deletion is always a mod (or admin) action
      verify_mod_action(&activity.actor, activity.object.id(), &community, context).await?;

      if community.local {
        // can only do this check for local community, in remote case it would try to fetch the
        // deleted community (which fails)
        verify_person_in_community(&activity.actor, &community, context).await?;

        // Make sure deleter is the top mod
        let mod_ = &activity.actor.dereference(context).await?;
        let community_mods =
          CommunityModeratorView::for_community(&mut context.pool(), community.id).await?;
        is_top_mod_person(mod_, &community_mods)?;
      }
    }
    DeletableObjects::Person(person) => {
      verify_is_public(&activity.to, &[])?;
      verify_person(&activity.actor, context).await?;
      verify_domains_match(activity.actor.inner(), person.id())?;
    }
    DeletableObjects::Post(p) => {
      let community = activity.community(context).await?;
      verify_visibility(&activity.to, &[], &community)?;
      verify_delete_post_or_comment(
        &activity.actor,
        &p.ap_id.clone().into(),
        &community,
        is_mod_action,
        context,
      )
      .await?;
    }
    DeletableObjects::Comment(c) => {
      let community = activity.community(context).await?;
      verify_visibility(&activity.to, &[], &community)?;
      verify_delete_post_or_comment(
        &activity.actor,
        &c.ap_id.clone().into(),
        &community,
        is_mod_action,
        context,
      )
      .await?;
    }
    DeletableObjects::PrivateMessage(_) => {
      verify_person(&activity.actor, context).await?;
      verify_domains_match(activity.actor.inner(), activity.object.id())?;
    }
  }
  Ok(())
}

async fn verify_delete_post_or_comment(
  actor: &ObjectId<ApubPerson>,
  object_id: &Url,
  community: &ApubCommunity,
  is_mod_action: bool,
  context: &Data<LemmyContext>,
) -> LemmyResult<()> {
  check_community_deleted_removed(community)?;
  if is_mod_action {
    verify_mod_action(actor, object_id, community, context).await?;
  } else {
    verify_person_in_community(actor, community, context).await?;
    // domain of post ap_id and post.creator ap_id are identical, so we just check the former
    verify_domains_match(actor.inner(), object_id)?;
  }
  Ok(())
}

/// Write deletion or restoring of an object to the database, and send websocket message.
async fn receive_delete_action(
  object: &Url,
  actor: &ObjectId<ApubPerson>,
  deleted: bool,
  do_purge_user_account: Option<bool>,
  context: &Data<LemmyContext>,
) -> LemmyResult<()> {
  match DeletableObjects::read_from_db(object, context).await? {
    DeletableObjects::Community(community) => {
      if community.local {
        let mod_: Person = actor.dereference(context).await?.deref().clone();
        let object = DeletableObjects::Community(community.clone());
        let c: Community = community.deref().clone();
        send_apub_delete_in_community(mod_, c, object, None, true, None, context).await?;
      }

      Community::update(
        &mut context.pool(),
        community.id,
        &CommunityUpdateForm {
          deleted: Some(deleted),
          ..Default::default()
        },
      )
      .await?;
    }
    DeletableObjects::Person(person) => {
      let site_view = SiteView::read_local(&mut context.pool()).await?;
      let local_instance_id = site_view.site.instance_id;

      let mut form = DeleteUserForm {
        person_id: person.id,
        delete_content: do_purge_user_account.unwrap_or(false),
      };
      form = plugin_hook_before("federated_user_before_delete", form).await?;
      if form.delete_content {
        let context = context.clone();
        spawn_try_task(
          async move { purge_user_account(person.id, local_instance_id, &context).await },
        );
      } else {
        Person::delete_account(&mut context.pool(), person.id, local_instance_id).await?;
      }
      plugin_hook_after("federated_user_after_delete", &form);
    }
    DeletableObjects::Post(post) => {
      if deleted != post.deleted {
        Post::update(
          &mut context.pool(),
          post.id,
          &PostUpdateForm {
            deleted: Some(deleted),
            ..Default::default()
          },
        )
        .await?;
      }
    }
    DeletableObjects::Comment(comment) => {
      if deleted != comment.deleted {
        Comment::update(
          &mut context.pool(),
          comment.id,
          &CommentUpdateForm {
            deleted: Some(deleted),
            ..Default::default()
          },
        )
        .await?;
      }
    }
    DeletableObjects::PrivateMessage(pm) => {
      DbPrivateMessage::update(
        &mut context.pool(),
        pm.id,
        &PrivateMessageUpdateForm {
          deleted: Some(deleted),
          ..Default::default()
        },
      )
      .await?;
    }
  }
  Ok(())
}
