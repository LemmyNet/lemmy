//! Access matrix for the single report endpoints. Only admins and moderators of the report's
//! community may read a report, and a report the caller may not see gives the same error as a
//! report that does not exist.

use crate::reports::{
  comment_report::get::get_comment_report,
  community_report::get::get_community_report,
  post_report::get::get_post_report,
  private_message_report::get::get_pm_report,
};
use actix_web::web::{Data, Query};
use lemmy_api_utils::context::LemmyContext;
use lemmy_db_schema::{
  source::{
    comment::{Comment, CommentInsertForm},
    comment_report::{CommentReport, CommentReportForm},
    community::{
      Community,
      CommunityActions,
      CommunityInsertForm,
      CommunityModeratorForm,
      CommunityPersonBanForm,
    },
    community_report::{CommunityReport, CommunityReportForm},
    instance::{Instance, InstanceActions, InstanceBanForm},
    local_user::{LocalUser, LocalUserInsertForm},
    person::{Person, PersonInsertForm, PersonUpdateForm},
    post::{Post, PostInsertForm},
    post_report::{PostReport, PostReportForm},
    private_message::{PrivateMessage, PrivateMessageInsertForm},
    private_message_report::{PrivateMessageReport, PrivateMessageReportForm},
  },
  traits::{Bannable, Reportable},
};
use lemmy_db_schema_file::newtypes::{
  CommentReportId,
  CommunityReportId,
  PostReportId,
  PrivateMessageReportId,
};
use lemmy_db_views_local_user::LocalUserView;
use lemmy_db_views_report_combined::{
  ReportCombinedView,
  ReportCombinedViewInternal,
  api::{GetCommentReport, GetCommunityReport, GetPostReport, GetPrivateMessageReport},
  impls::ReportCombinedQuery,
};
use lemmy_diesel_utils::{connection::DbPool, traits::Crud};
use lemmy_utils::error::{LemmyErrorType, LemmyResult};
use pretty_assertions::assert_eq;
use serial_test::serial;

const UNKNOWN_ID: i32 = i32::MAX;

struct Reports {
  post: PostReportId,
  /// A post report flagged as breaking instance rules, which only admins handle
  post_instance_rules: PostReportId,
  comment: CommentReportId,
  community: CommunityReportId,
  private_message: PrivateMessageReportId,
}

/// The outcome of each endpoint for one user: `Ok(())` if the report was returned, otherwise
/// the error type
#[derive(Debug, PartialEq)]
struct Outcome {
  post: Result<(), LemmyErrorType>,
  post_instance_rules: Result<(), LemmyErrorType>,
  comment: Result<(), LemmyErrorType>,
  community: Result<(), LemmyErrorType>,
  private_message: Result<(), LemmyErrorType>,
}

impl Outcome {
  fn all(res: Result<(), LemmyErrorType>) -> Self {
    Outcome {
      post: res.clone(),
      post_instance_rules: res.clone(),
      comment: res.clone(),
      community: res.clone(),
      private_message: res,
    }
  }
}

fn error_type<T>(res: LemmyResult<T>) -> Result<(), LemmyErrorType> {
  res.map(|_| ()).map_err(|e| e.error_type)
}

async fn get_all(
  context: &Data<LemmyContext>,
  user: &LocalUserView,
  reports: &Reports,
) -> LemmyResult<Outcome> {
  // Read the user again, so bans and deletions made after creating the view are seen, like
  // the session middleware does on every request
  let user = LocalUserView::read_person(&mut context.pool(), user.person.id).await?;
  let post = |report_id| {
    get_post_report(
      Query(GetPostReport { report_id }),
      context.clone(),
      user.clone(),
    )
  };
  Ok(Outcome {
    post: error_type(post(reports.post).await),
    post_instance_rules: error_type(post(reports.post_instance_rules).await),
    comment: error_type(
      get_comment_report(
        Query(GetCommentReport {
          report_id: reports.comment,
        }),
        context.clone(),
        user.clone(),
      )
      .await,
    ),
    community: error_type(
      get_community_report(
        Query(GetCommunityReport {
          report_id: reports.community,
        }),
        context.clone(),
        user.clone(),
      )
      .await,
    ),
    private_message: error_type(
      get_pm_report(
        Query(GetPrivateMessageReport {
          report_id: reports.private_message,
        }),
        context.clone(),
        user.clone(),
      )
      .await,
    ),
  })
}

async fn create_user(
  pool: &mut DbPool<'_>,
  instance: &Instance,
  name: &str,
  admin: bool,
) -> LemmyResult<LocalUserView> {
  let person = Person::create(pool, &PersonInsertForm::test_form(instance.id, name)).await?;
  let form = if admin {
    LocalUserInsertForm::test_form_admin(person.id)
  } else {
    LocalUserInsertForm::test_form(person.id)
  };
  LocalUser::create(pool, &form, vec![]).await?;
  LocalUserView::read_person(pool, person.id).await
}

async fn create_community(
  pool: &mut DbPool<'_>,
  instance: &Instance,
  name: &str,
) -> LemmyResult<Community> {
  let form = CommunityInsertForm::new(instance.id, name.to_string(), "pubkey".to_string());
  Community::create(pool, &form).await
}

async fn make_mod(
  pool: &mut DbPool<'_>,
  community: &Community,
  user: &LocalUserView,
) -> LemmyResult<()> {
  let form = CommunityModeratorForm::new(community.id, user.person.id);
  CommunityActions::join(pool, &form).await?;
  Ok(())
}

async fn ban_from_community(
  pool: &mut DbPool<'_>,
  community: &Community,
  user: &LocalUserView,
) -> LemmyResult<()> {
  let form = CommunityPersonBanForm::new(community.id, user.person.id);
  CommunityActions::ban(pool, &form).await?;
  Ok(())
}

#[tokio::test]
#[serial]
async fn test_get_report_access() -> LemmyResult<()> {
  let context = LemmyContext::init_test_context().await;
  let context = Data::new((*context).clone());
  let pool = &mut context.pool();

  let instance = Instance::read_or_create(pool, "get-report.tld").await?;
  let admin = create_user(pool, &instance, "gr_admin", true).await?;
  let banned_admin = create_user(pool, &instance, "gr_banned_admin", true).await?;
  let mod_a = create_user(pool, &instance, "gr_mod_a", false).await?;
  let mod_b = create_user(pool, &instance, "gr_mod_b", false).await?;
  let former_mod = create_user(pool, &instance, "gr_former_mod", false).await?;
  let banned_mod = create_user(pool, &instance, "gr_banned_mod", false).await?;
  let site_banned_mod = create_user(pool, &instance, "gr_site_banned_mod", false).await?;
  let deleted_mod = create_user(pool, &instance, "gr_deleted_mod", false).await?;
  let reporter = create_user(pool, &instance, "gr_reporter", false).await?;
  let reported = create_user(pool, &instance, "gr_reported", false).await?;
  let user = create_user(pool, &instance, "gr_user", false).await?;

  let community_a = create_community(pool, &instance, "gr_community_a").await?;
  let community_b = create_community(pool, &instance, "gr_community_b").await?;
  for m in [
    &mod_a,
    &former_mod,
    &banned_mod,
    &site_banned_mod,
    &deleted_mod,
  ] {
    make_mod(pool, &community_a, m).await?;
  }
  make_mod(pool, &community_b, &mod_b).await?;
  // The former mod stays a mod of another community, so only the report query can stop them
  make_mod(pool, &community_b, &former_mod).await?;

  // Reports of the reported user's content, all made by the reporter
  let post_form = PostInsertForm::new("gr post".into(), reported.person.id, community_a.id);
  let post = Post::create(pool, &post_form).await?;
  let comment_form = CommentInsertForm::new(
    reported.person.id,
    post.id,
    community_a.id,
    "gr comment".into(),
  );
  let comment = Comment::create(pool, &comment_form, None).await?;
  let pm_form = PrivateMessageInsertForm::new(
    reported.person.id,
    reporter.person.id,
    "gr private message".into(),
  );
  let pm = PrivateMessage::create(pool, &pm_form).await?;

  let post_report_form = |violates_instance_rules| PostReportForm {
    creator_id: reporter.person.id,
    post_id: post.id,
    original_post_name: post.name.clone(),
    original_post_url: None,
    original_post_body: None,
    reason: "gr reason".into(),
    violates_instance_rules,
  };
  let post_report = PostReport::report(pool, &post_report_form(false)).await?;
  // A second report of the same post, by someone else
  let post_instance_rules_report = PostReport::report(
    pool,
    &PostReportForm {
      creator_id: user.person.id,
      ..post_report_form(true)
    },
  )
  .await?;
  let comment_report = CommentReport::report(
    pool,
    &CommentReportForm {
      creator_id: reporter.person.id,
      comment_id: comment.id,
      original_comment_text: comment.content.clone(),
      reason: "gr reason".into(),
      violates_instance_rules: false,
    },
  )
  .await?;
  let community_report = CommunityReport::report(
    pool,
    &CommunityReportForm {
      creator_id: reporter.person.id,
      community_id: community_a.id,
      original_community_name: community_a.name.clone(),
      original_community_title: community_a.title.clone(),
      original_community_summary: None,
      original_community_sidebar: None,
      original_community_icon: None,
      original_community_banner: None,
      reason: "gr reason".into(),
    },
  )
  .await?;
  let pm_report = PrivateMessageReport::report(
    pool,
    &PrivateMessageReportForm {
      creator_id: reporter.person.id,
      private_message_id: pm.id,
      original_pm_text: pm.content.clone(),
      reason: "gr reason".into(),
    },
  )
  .await?;
  let reports = Reports {
    post: post_report.id,
    post_instance_rules: post_instance_rules_report.id,
    comment: comment_report.id,
    community: community_report.id,
    private_message: pm_report.id,
  };
  let unknown = Reports {
    post: PostReportId(UNKNOWN_ID),
    post_instance_rules: PostReportId(UNKNOWN_ID),
    comment: CommentReportId(UNKNOWN_ID),
    community: CommunityReportId(UNKNOWN_ID),
    private_message: PrivateMessageReportId(UNKNOWN_ID),
  };

  let not_found = Err(LemmyErrorType::NotFound);
  let not_mod = Err(LemmyErrorType::NotAModOrAdmin);

  // Admins see every report
  assert_eq!(
    Outcome::all(Ok(())),
    get_all(&context, &admin, &reports).await?
  );

  // A mod of the community sees its post and comment reports. Reports about instance rules,
  // the community itself or private messages go to admins only, like in the report list.
  let mod_outcome = Outcome {
    post: Ok(()),
    post_instance_rules: not_found.clone(),
    comment: Ok(()),
    community: not_found.clone(),
    private_message: not_found.clone(),
  };
  assert_eq!(mod_outcome, get_all(&context, &mod_a, &reports).await?);
  assert_eq!(mod_outcome, get_all(&context, &former_mod, &reports).await?);

  // A mod of another community gets the same answer as for reports that don't exist
  assert_eq!(
    Outcome::all(not_found.clone()),
    get_all(&context, &mod_b, &reports).await?
  );
  for u in [&admin, &mod_a, &mod_b] {
    assert_eq!(
      Outcome::all(not_found.clone()),
      get_all(&context, u, &unknown).await?
    );
  }

  // Reporter, reported user and normal users may not read reports, not even their own, and
  // get the same answer whether the report exists or not
  for u in [&reporter, &reported, &user] {
    assert_eq!(
      Outcome::all(not_mod.clone()),
      get_all(&context, u, &reports).await?
    );
    assert_eq!(
      Outcome::all(not_mod.clone()),
      get_all(&context, u, &unknown).await?
    );
  }

  // Access is checked against the current state on every request: a mod who is removed loses
  // access at once
  let form = CommunityModeratorForm::new(community_a.id, former_mod.person.id);
  CommunityActions::leave(pool, &form).await?;
  assert_eq!(
    Outcome::all(not_found.clone()),
    get_all(&context, &former_mod, &reports).await?
  );

  // Mods and admins banned from the community lose access to its reports. A community ban
  // keeps the moderator role, so this is checked separately.
  ban_from_community(pool, &community_a, &banned_mod).await?;
  assert_eq!(
    Outcome::all(not_found.clone()),
    get_all(&context, &banned_mod, &reports).await?
  );
  ban_from_community(pool, &community_a, &banned_admin).await?;
  assert_eq!(
    Outcome {
      post: not_found.clone(),
      post_instance_rules: not_found.clone(),
      comment: not_found.clone(),
      community: not_found.clone(),
      private_message: Ok(()),
    },
    get_all(&context, &banned_admin, &reports).await?
  );

  // The unresolved report count matches what each user can read
  for (expected, u) in [(2, &mod_a), (0, &mod_b), (0, &banned_mod)] {
    let count = ReportCombinedViewInternal::get_report_count(pool, u).await?;
    assert_eq!(expected, count);
  }

  // Site banned and deleted mods have no access
  InstanceActions::ban(
    pool,
    &InstanceBanForm::new(site_banned_mod.person.id, instance.id, None),
  )
  .await?;
  assert_eq!(
    Outcome::all(Err(LemmyErrorType::SiteBan)),
    get_all(&context, &site_banned_mod, &reports).await?
  );
  let form = PersonUpdateForm {
    deleted: Some(true),
    ..Default::default()
  };
  Person::update(pool, deleted_mod.person.id, &form).await?;
  assert_eq!(
    Outcome::all(Err(LemmyErrorType::Deleted)),
    get_all(&context, &deleted_mod, &reports).await?
  );

  Instance::delete(pool, instance.id).await?;
  Ok(())
}

/// A ban by the instance of a federated community hides its reports, even though the user is
/// still a moderator there and not banned on their home instance.
#[tokio::test]
#[serial]
async fn test_get_report_community_instance_ban() -> LemmyResult<()> {
  let context = LemmyContext::init_test_context().await;
  let context = Data::new((*context).clone());
  let pool = &mut context.pool();

  let home = Instance::read_or_create(pool, "get-report-home.tld").await?;
  let remote = Instance::read_or_create(pool, "get-report-remote.tld").await?;
  let admin = create_user(pool, &home, "gri_admin", true).await?;
  let moderator = create_user(pool, &home, "gri_mod", false).await?;
  let reporter = create_user(pool, &home, "gri_reporter", false).await?;
  let community = create_community(pool, &remote, "gri_community").await?;
  make_mod(pool, &community, &moderator).await?;

  let post_form = PostInsertForm::new("gri post".into(), reporter.person.id, community.id);
  let post = Post::create(pool, &post_form).await?;
  let report_form = |violates_instance_rules| PostReportForm {
    creator_id: reporter.person.id,
    post_id: post.id,
    original_post_name: post.name.clone(),
    original_post_url: None,
    original_post_body: None,
    reason: "gri reason".into(),
    violates_instance_rules,
  };
  let report = PostReport::report(pool, &report_form(false)).await?;
  // Admins only count fresh reports about instance rules, so each of them counts one report
  // before the ban
  PostReport::report(
    pool,
    &PostReportForm {
      creator_id: admin.person.id,
      ..report_form(true)
    },
  )
  .await?;

  let get = |user: LocalUserView| {
    let context = context.clone();
    async move {
      let user = LocalUserView::read_person(&mut context.pool(), user.person.id).await?;
      LemmyResult::Ok(error_type(
        get_post_report(
          Query(GetPostReport {
            report_id: report.id,
          }),
          context,
          user,
        )
        .await,
      ))
    }
  };
  assert_eq!(Ok(()), get(moderator.clone()).await?);
  assert_eq!(Ok(()), get(admin.clone()).await?);

  for u in [&moderator, &admin] {
    assert_eq!(
      1,
      ReportCombinedViewInternal::get_report_count(pool, u).await?
    );
    InstanceActions::ban(pool, &InstanceBanForm::new(u.person.id, remote.id, None)).await?;
    let u = LocalUserView::read_person(pool, u.person.id).await?;
    // Not banned on the home instance, so the site ban check doesn't apply
    assert!(!u.banned);
    assert_eq!(Err(LemmyErrorType::NotFound), get(u.clone()).await?);
    assert_eq!(
      0,
      ReportCombinedViewInternal::get_report_count(pool, &u).await?
    );
  }

  Instance::delete(pool, remote.id).await?;
  Instance::delete(pool, home.id).await?;
  Ok(())
}

/// Being the reporter or the reported user doesn't take away access a moderator or admin has
/// anyway: they read the report like in the report list.
#[tokio::test]
#[serial]
async fn test_get_report_mod_as_reporter_or_reported() -> LemmyResult<()> {
  let context = LemmyContext::init_test_context().await;
  let context = Data::new((*context).clone());
  let pool = &mut context.pool();

  let instance = Instance::read_or_create(pool, "get-report-self.tld").await?;
  let admin = create_user(pool, &instance, "grs_admin", true).await?;
  let mod_reporter = create_user(pool, &instance, "grs_mod_reporter", false).await?;
  let mod_reported = create_user(pool, &instance, "grs_mod_reported", false).await?;
  let community = create_community(pool, &instance, "grs_community").await?;
  make_mod(pool, &community, &mod_reporter).await?;
  make_mod(pool, &community, &mod_reported).await?;

  let post_form = PostInsertForm::new("grs post".into(), mod_reported.person.id, community.id);
  let post = Post::create(pool, &post_form).await?;
  let report_form = |creator_id| PostReportForm {
    creator_id,
    post_id: post.id,
    original_post_name: post.name.clone(),
    original_post_url: None,
    original_post_body: None,
    reason: "grs reason".into(),
    violates_instance_rules: false,
  };
  // Filed by a mod of the community about another mod's post, and by an admin
  let by_mod = PostReport::report(pool, &report_form(mod_reporter.person.id)).await?;
  let by_admin = PostReport::report(pool, &report_form(admin.person.id)).await?;

  for u in [&mod_reporter, &mod_reported, &admin] {
    // Admins see community rule violations in the list with this flag, the single read always
    // sets it
    let query = ReportCombinedQuery {
      show_community_rule_violations: Some(true),
      ..Default::default()
    };
    let mut listed: Vec<PostReportId> = query
      .list(pool, u)
      .await?
      .iter()
      .filter_map(|r| match r {
        ReportCombinedView::Post(v) => Some(v.post_report.id),
        _ => None,
      })
      .collect();
    listed.sort_by_key(|id| id.0);
    let mut expected = vec![by_mod.id, by_admin.id];
    expected.sort_by_key(|id| id.0);
    assert_eq!(expected, listed);

    for report_id in [by_mod.id, by_admin.id] {
      let res = get_post_report(
        Query(GetPostReport { report_id }),
        context.clone(),
        u.clone(),
      )
      .await?;
      assert_eq!(report_id, res.post_report_view.post_report.id);
    }
  }

  Instance::delete(pool, instance.id).await?;
  Ok(())
}
