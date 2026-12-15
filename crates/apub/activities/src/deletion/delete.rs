use crate::{
  MOD_ACTION_DEFAULT_REASON,
  deletion::{DeletableObjects, receive_delete_action, verify_delete_activity},
  generate_activity_id,
  protocol::{IdOrNestedObject, deletion::delete::Delete},
};
use activitypub_federation::{config::Data, kinds::activity::DeleteType, traits::Activity};
use lemmy_api_utils::{context::LemmyContext, notify::notify_mod_action};
use lemmy_apub_objects::objects::person::ApubPerson;
use lemmy_db_schema::{
  source::{
    comment::{Comment, CommentUpdateForm},
    comment_report::CommentReport,
    community::{Community, CommunityUpdateForm},
    community_report::CommunityReport,
    modlog::{Modlog, ModlogInsertForm},
    post::{Post, PostUpdateForm},
    post_report::PostReport,
  },
  traits::Reportable,
};
use lemmy_db_views_community_moderator::CommunityModeratorView;
use lemmy_diesel_utils::traits::Crud;
use lemmy_utils::error::{LemmyError, LemmyErrorType, LemmyResult, UntranslatedError};
use url::Url;

#[async_trait::async_trait]
impl Activity for Delete {
  type DataType = LemmyContext;
  type Error = LemmyError;

  fn id(&self) -> &Url {
    &self.id
  }

  fn actor(&self) -> &Url {
    self.actor.inner()
  }

  async fn verify(&self, context: &Data<Self::DataType>) -> LemmyResult<()> {
    verify_delete_activity(self, self.summary.is_some(), context).await?;
    Ok(())
  }

  async fn receive(self, context: &Data<LemmyContext>) -> LemmyResult<()> {
    if let Some(reason) = self.summary {
      // We set reason to empty string if it doesn't exist, to distinguish between delete and
      // remove. Here we change it back to option, so we don't write it to db.
      let reason = if reason.is_empty() {
        None
      } else {
        Some(reason)
      };
      receive_remove_action(
        &self.actor.dereference(context).await?,
        self.object.id(),
        reason,
        self.with_replies,
        context,
      )
      .await
    } else {
      receive_delete_action(
        self.object.id(),
        &self.actor,
        true,
        self.remove_data,
        context,
      )
      .await
    }
  }
}

impl Delete {
  pub(in crate::deletion) fn new(
    actor: &ApubPerson,
    object: DeletableObjects,
    to: Vec<Url>,
    community: Option<&Community>,
    summary: Option<String>,
    with_replies: Option<bool>,
    context: &Data<LemmyContext>,
  ) -> LemmyResult<Delete> {
    let id = generate_activity_id(DeleteType::Delete, context)?;
    let cc: Option<Url> = community.map(|c| c.ap_id.clone().into());
    Ok(Delete {
      actor: actor.ap_id.clone().into(),
      to,
      object: IdOrNestedObject::Id(object.id().clone()),
      cc: cc.into_iter().collect(),
      kind: DeleteType::Delete,
      summary,
      id,
      audience: community.map(|c| c.ap_id.clone().into()),
      remove_data: None,
      with_replies,
    })
  }
}

pub(crate) async fn receive_remove_action(
  actor: &ApubPerson,
  object: &Url,
  reason: Option<String>,
  with_replies: Option<bool>,
  context: &Data<LemmyContext>,
) -> LemmyResult<()> {
  let reason = reason.unwrap_or_else(|| MOD_ACTION_DEFAULT_REASON.to_string());
  match DeletableObjects::read_from_db(object, context).await? {
    DeletableObjects::Community(community) => {
      if community.local {
        return Err(UntranslatedError::OnlyLocalAdminCanRemoveCommunity.into());
      }
      // Incoming remove sets `resolved` only. A community report has no item creator, so the open
      // queue keeps it only when the reporter is local.
      CommunityReport::resolve_all_for_object_apub(&mut context.pool(), community.id, actor.id)
        .await?;
      let community_owner =
        CommunityModeratorView::top_mod_for_community(&mut context.pool(), community.id).await?;
      let form = ModlogInsertForm::admin_remove_community(
        actor,
        community.id,
        community_owner,
        true,
        &reason,
      );
      let action = Modlog::create(&mut context.pool(), &[form]).await?;
      notify_mod_action(action.clone(), context.app_data());

      Community::update(
        &mut context.pool(),
        community.id,
        &CommunityUpdateForm {
          removed: Some(true),
          ..Default::default()
        },
      )
      .await?;
    }
    DeletableObjects::Post(post) => {
      PostReport::resolve_all_for_object_apub(&mut context.pool(), post.id, actor.id).await?;
      let form = ModlogInsertForm::mod_remove_post(actor.id, &post, true, &reason, None);
      let action = Modlog::create(&mut context.pool(), &[form]).await?;
      notify_mod_action(action, context.app_data());
      let post = Post::update(
        &mut context.pool(),
        post.id,
        &PostUpdateForm {
          removed: Some(true),
          ..Default::default()
        },
      )
      .await?;

      let remove_children = with_replies.unwrap_or_default();
      if remove_children {
        CommentReport::resolve_all_for_post_apub(&mut context.pool(), post.id, actor.id).await?;
        let updated_comments: Vec<Comment> =
          Comment::update_removed_for_post(&mut context.pool(), post.id, true).await?;

        let forms: Vec<_> = updated_comments
          .iter()
          // Filter out deleted comments here so their content doesn't show up in the modlog.
          .filter(|c| !c.deleted)
          .map(|comment| {
            ModlogInsertForm::mod_remove_comment(
              actor.id,
              comment,
              post.community_id,
              true,
              &reason,
              None,
            )
          })
          .collect();

        let actions = Modlog::create(&mut context.pool(), &forms).await?;
        notify_mod_action(actions, context);
      }
    }
    DeletableObjects::Comment(comment) => {
      let remove_children = with_replies.unwrap_or_default();

      // Read the post to get the community_id
      let community_id = Post::read(&mut context.pool(), comment.post_id)
        .await?
        .community_id;

      if remove_children {
        CommentReport::resolve_all_for_thread_apub(&mut context.pool(), &comment.path, actor.id)
          .await?;
        let updated_comments: Vec<Comment> = Comment::update_removed_for_comment_and_children(
          &mut context.pool(),
          &comment.path,
          true,
        )
        .await?;

        let forms: Vec<_> = updated_comments
          .iter()
          // Filter out deleted comments here so their content doesn't show up in the modlog.
          .filter(|c| !c.deleted)
          .map(|comment| {
            ModlogInsertForm::mod_remove_comment(
              actor.id,
              comment,
              community_id,
              true,
              &reason,
              None,
            )
          })
          .collect();

        let actions = Modlog::create(&mut context.pool(), &forms).await?;
        notify_mod_action(actions, context);
      } else {
        CommentReport::resolve_all_for_object_apub(&mut context.pool(), comment.id, actor.id)
          .await?;
        let form = ModlogInsertForm::mod_remove_comment(
          actor.id,
          &comment,
          community_id,
          true,
          &reason,
          None,
        );
        let action = Modlog::create(&mut context.pool(), &[form]).await?;
        notify_mod_action(action, context.app_data());
        Comment::update(
          &mut context.pool(),
          comment.id,
          &CommentUpdateForm {
            removed: Some(true),
            ..Default::default()
          },
        )
        .await?;
      }
    }
    // TODO these need to be implemented yet, for now, return errors
    DeletableObjects::PrivateMessage(_) => return Err(LemmyErrorType::NotFound.into()),
    DeletableObjects::Person(_) => return Err(LemmyErrorType::NotFound.into()),
  }
  Ok(())
}
