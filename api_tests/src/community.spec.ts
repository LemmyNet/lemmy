jest.setTimeout(120000);

import { AddModToCommunity } from "lemmy-js-client/dist/types/AddModToCommunity";
import {
  alpha,
  beta,
  gamma,
  setupLogins,
  resolveCommunity,
  createCommunity,
  deleteCommunity,
  removeCommunity,
  getCommunity,
  followCommunity,
  banPersonFromCommunity,
  resolvePerson,
  createPost,
  getPost,
  resolvePost,
  registerUser,
  getPosts,
  getComments,
  createComment,
  getCommunityByName,
  waitUntil,
  alphaUrl,
  delta,
  editCommunity,
  unfollows,
  getMyUser,
  userBlockInstanceCommunities,
  resolveBetaCommunity,
  reportCommunity,
  randomString,
  assertCommunityFederation,
  listReports,
  statusBadRequest,
  jestLemmyError,
  resolveMultiCommunity,
  searchPostLocal,
  expectSuccess,
  waitUntilSuccess,
  resolveFailure,
  expectFailure,
  resolvePostFailure,
  listCommunityPendingFollows,
} from "./shared";
import { AdminAllowInstanceParams } from "lemmy-js-client/dist/types/AdminAllowInstanceParams";
import {
  CommunityReport,
  CommunityReportView,
  EditCommunity,
  FollowMultiCommunity,
  GetPosts,
  LemmyError,
  ReportCombinedView,
  ResolveCommunityReport,
} from "lemmy-js-client";

beforeAll(setupLogins);
afterAll(unfollows);

test("Create community", async () => {
  const communityRes = await createCommunity(alpha).then(expectSuccess);
  expect(communityRes.community_view.community.name).toBeDefined();

  // A dupe check
  const prevName = communityRes.community_view.community.name;
  await jestLemmyError(
    () => createCommunity(alpha, prevName).then(expectFailure),
    new LemmyError("already_exists", statusBadRequest),
  );

  // Cache the community on beta, make sure it has the other fields
  const searchShort = `!${prevName}@lemmy-alpha:8541`;
  const betaCommunity = await resolveCommunity(beta, searchShort);
  assertCommunityFederation(betaCommunity, communityRes.community_view);
});

test("Delete community", async () => {
  const communityRes = await createCommunity(beta).then(expectSuccess);

  // Cache the community on Alpha
  const searchShort = `!${communityRes.community_view.community.name}@lemmy-beta:8551`;
  const alphaCommunity = await resolveCommunity(alpha, searchShort);
  if (!alphaCommunity) {
    throw new Error("Missing alpha community");
  }
  assertCommunityFederation(alphaCommunity, communityRes.community_view);

  // Follow the community from alpha
  const follow = await followCommunity(
    alpha,
    true,
    alphaCommunity.community.id,
  );

  // Make sure the follow response went through
  expect(follow.community_view.community.local).toBe(false);

  const deleteCommunityRes = await deleteCommunity(
    beta,
    true,
    communityRes.community_view.community.id,
  ).then(expectSuccess);
  expect(deleteCommunityRes.community_view.community.deleted).toBe(true);
  expect(deleteCommunityRes.community_view.community.title).toBe(
    communityRes.community_view.community.title,
  );

  // Make sure it got deleted on A
  const communityOnAlphaDeleted = await waitUntilSuccess(
    () => getCommunity(alpha, alphaCommunity.community.id),
    g => g.community_view.community.deleted,
  );
  expect(communityOnAlphaDeleted.community_view.community.deleted).toBe(true);

  // Undelete
  const undeleteCommunityRes = await deleteCommunity(
    beta,
    false,
    communityRes.community_view.community.id,
  ).then(expectSuccess);
  expect(undeleteCommunityRes.community_view.community.deleted).toBe(false);

  // Make sure it got undeleted on A
  const communityOnAlphaUnDeleted = await waitUntilSuccess(
    () => getCommunity(alpha, alphaCommunity.community.id),
    g => !g.community_view.community.deleted,
  );
  expect(communityOnAlphaUnDeleted.community_view.community.deleted).toBe(
    false,
  );
});

test("Remove community", async () => {
  const communityRes = await createCommunity(beta).then(expectSuccess);

  // Cache the community on Alpha
  const searchShort = `!${communityRes.community_view.community.name}@lemmy-beta:8551`;
  const alphaCommunity = await resolveCommunity(alpha, searchShort);
  if (!alphaCommunity) {
    throw new Error("Missing alpha community");
  }
  assertCommunityFederation(alphaCommunity, communityRes.community_view);

  // Follow the community from alpha
  const follow = await followCommunity(
    alpha,
    true,
    alphaCommunity.community.id,
  );

  // Make sure the follow response went through
  expect(follow.community_view.community.local).toBe(false);

  const removeCommunityRes = await removeCommunity(
    beta,
    true,
    communityRes.community_view.community.id,
  ).then(expectSuccess);
  expect(removeCommunityRes.community_view.community.removed).toBe(true);
  expect(removeCommunityRes.community_view.community.title).toBe(
    communityRes.community_view.community.title,
  );

  // Make sure it got Removed on A
  const communityOnAlphaRemoved = await waitUntilSuccess(
    () => getCommunity(alpha, alphaCommunity.community.id),
    g => g.community_view.community.removed,
  );
  expect(communityOnAlphaRemoved.community_view.community.removed).toBe(true);

  // unremove
  const unremoveCommunityRes = await removeCommunity(
    beta,
    false,
    communityRes.community_view.community.id,
  ).then(expectSuccess);
  expect(unremoveCommunityRes.community_view.community.removed).toBe(false);

  // Make sure it got undeleted on A
  const communityOnAlphaUnRemoved = await waitUntilSuccess(
    () => getCommunity(alpha, alphaCommunity.community.id),
    g => !g.community_view.community.removed,
  );
  expect(communityOnAlphaUnRemoved.community_view.community.removed).toBe(
    false,
  );
});

test("Report a community", async () => {
  // Create community on alpha
  const alphaCommunity = await createCommunity(alpha).then(expectSuccess);
  expect(alphaCommunity.community_view.community).toBeDefined();

  // Send report from beta
  const betaCommunity = await resolveCommunity(
    beta,
    alphaCommunity.community_view.community.ap_id,
  );
  const betaReport = (
    await reportCommunity(
      beta,
      betaCommunity!.community.id,
      randomString(10),
    ).then(expectSuccess)
  ).community_report_view.community_report;
  expect(betaReport).toBeDefined();

  // Report was federated to alpha
  const alphaReport = (
    (await waitUntil(
      () =>
        listReports(alpha)
          .then(expectSuccess)
          .then(p =>
            p.items.find(r => {
              return checkCommunityReportName(r, betaReport);
            }),
          ),
      res => !!res,
    ))! as CommunityReportView
  ).community_report;
  expect(alphaReport).toBeDefined();
  expect(alphaReport.resolved).toBe(false);
  expect(alphaReport.original_community_name).toBe(
    betaReport.original_community_name,
  );
  expect(alphaReport.original_community_title).toBe(
    betaReport.original_community_title,
  );
  expect(alphaReport.original_community_banner).toBe(
    betaReport.original_community_banner,
  );
  expect(alphaReport.original_community_sidebar).toBe(
    betaReport.original_community_sidebar,
  );
  expect(alphaReport.original_community_icon).toBe(
    betaReport.original_community_icon,
  );
  expect(alphaReport.original_community_sidebar).toBe(
    betaReport.original_community_sidebar,
  );
  expect(alphaReport.reason).toBe(betaReport.reason);

  // Resolve report as admin of the community's instance
  const resolveParams: ResolveCommunityReport = {
    report_id: alphaReport.id,
    resolved: true,
  };
  const resolve = await alpha
    .resolveCommunityReport(resolveParams)
    .then(expectSuccess);
  expect(resolve.community_report_view.community_report.resolved).toBeTruthy();

  // Report should be marked resolved on reporter's instance
  const resolvedReport = (
    (await waitUntil(
      () =>
        listReports(beta)
          .then(expectSuccess)
          .then(p =>
            p.items.find(r => {
              return (
                checkCommunityReportName(r, alphaReport) && r.resolver != null
              );
            }),
          ),
      res => !!res,
    )) as CommunityReportView
  ).community_report;
  expect(resolvedReport).toBeDefined();
  expect(resolvedReport.resolved).toBe(true);
});

test("Search for beta community", async () => {
  const communityRes = await createCommunity(beta).then(expectSuccess);
  expect(communityRes.community_view.community.name).toBeDefined();

  const searchShort = `!${communityRes.community_view.community.name}@lemmy-beta:8551`;
  const alphaCommunity = await resolveCommunity(alpha, searchShort);
  assertCommunityFederation(alphaCommunity, communityRes.community_view);
});

test("Admin actions in remote community are not federated to origin", async () => {
  // create a community on alpha
  const communityRes = (await createCommunity(alpha).then(expectSuccess))
    .community_view;
  expect(communityRes.community.name).toBeDefined();

  // gamma follows community and posts in it
  let gammaCommunity = await resolveCommunity(
    gamma,
    communityRes.community.ap_id,
  );
  if (!gammaCommunity) {
    throw new Error("Missing gamma community");
  }
  await followCommunity(gamma, true, gammaCommunity.community.id);
  gammaCommunity = await waitUntil(
    () => resolveCommunity(gamma, communityRes.community.ap_id),
    g => g?.community_actions?.follow_state == "accepted",
  );
  if (!gammaCommunity) {
    throw new Error("Missing gamma community");
  }
  expect(gammaCommunity.community_actions?.follow_state).toBe("accepted");
  const gammaPost = (
    await createPost(gamma, gammaCommunity.community.id).then(expectSuccess)
  ).post_view;
  expect(gammaPost.post.id).toBeDefined();
  expect(gammaPost.creator_banned_from_community).toBe(false);

  // admin of beta decides to ban gamma from community
  const betaCommunity = await resolveCommunity(
    beta,
    communityRes.community.ap_id,
  );
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }
  const bannedUserInfo1 = (await getMyUser(gamma).then(expectSuccess))
    .local_user_view.person;
  if (!bannedUserInfo1) {
    throw new Error("Missing banned user 1");
  }
  const bannedUserInfo2 = await resolvePerson(beta, bannedUserInfo1.ap_id);

  if (!bannedUserInfo2) {
    throw new Error("Missing banned user 2");
  }
  const banRes = await banPersonFromCommunity(
    beta,
    bannedUserInfo2.person.id,
    betaCommunity.community.id,
    true,
    true,
  );
  expect(banRes).toBeDefined();

  // ban doesn't federate to community's origin instance alpha
  const alphaPost = await resolvePost(alpha, gammaPost.post);
  expect(alphaPost?.creator_banned_from_community).toBe(false);

  // and neither to gamma
  const gammaPost2 = await getPost(gamma, gammaPost.post.id).then(
    expectSuccess,
  );
  expect(gammaPost2.post_view.creator_banned_from_community).toBe(false);
});

test("moderator view", async () => {
  // register a new user with their own community on alpha and post to it
  const otherUser = await registerUser(alpha, alphaUrl);

  const otherCommunity = (await createCommunity(otherUser).then(expectSuccess))
    .community_view;
  expect(otherCommunity.community.name).toBeDefined();
  const otherPost = (
    await createPost(otherUser, otherCommunity.community.id).then(expectSuccess)
  ).post_view;
  expect(otherPost.post.id).toBeDefined();

  const otherComment = (
    await createComment(otherUser, otherPost.post.id).then(expectSuccess)
  ).comment_view;
  expect(otherComment.comment.id).toBeDefined();

  // create a community and post on alpha
  const alphaCommunity = (await createCommunity(alpha).then(expectSuccess))
    .community_view;
  expect(alphaCommunity.community.name).toBeDefined();
  const alphaPost = (
    await createPost(alpha, alphaCommunity.community.id).then(expectSuccess)
  ).post_view;
  expect(alphaPost.post.id).toBeDefined();

  const alphaComment = (
    await createComment(otherUser, alphaPost.post.id).then(expectSuccess)
  ).comment_view;
  expect(alphaComment.comment.id).toBeDefined();

  // other user also posts on alpha's community
  const otherAlphaPost = (
    await createPost(otherUser, alphaCommunity.community.id).then(expectSuccess)
  ).post_view;
  expect(otherAlphaPost.post.id).toBeDefined();

  const otherAlphaComment = (
    await createComment(otherUser, otherAlphaPost.post.id).then(expectSuccess)
  ).comment_view;
  expect(otherAlphaComment.comment.id).toBeDefined();

  // alpha lists posts and comments on home page, should contain all posts that were made
  let posts = (await getPosts(alpha, "all").then(expectSuccess)).items;
  expect(posts).toBeDefined();
  let postIds = posts.map(post => post.post.id);

  let comments = (
    await getComments(alpha, undefined, "all").then(expectSuccess)
  ).items;
  expect(comments).toBeDefined();
  let commentIds = comments.map(comment => comment.comment.id);

  expect(postIds).toContain(otherPost.post.id);
  expect(commentIds).toContain(otherComment.comment.id);

  expect(postIds).toContain(alphaPost.post.id);
  expect(commentIds).toContain(alphaComment.comment.id);

  expect(postIds).toContain(otherAlphaPost.post.id);
  expect(commentIds).toContain(otherAlphaComment.comment.id);

  // in moderator view, alpha should not see otherPost, which was posted on a community alpha doesn't moderate
  posts = (await getPosts(alpha, "moderator_view").then(expectSuccess)).items;
  expect(posts).toBeDefined();
  postIds = posts.map(post => post.post.id);

  comments = (
    await getComments(alpha, undefined, "moderator_view").then(expectSuccess)
  ).items;
  expect(comments).toBeDefined();
  commentIds = comments.map(comment => comment.comment.id);

  expect(postIds).not.toContain(otherPost.post.id);
  expect(commentIds).not.toContain(otherComment.comment.id);

  expect(postIds).toContain(alphaPost.post.id);
  expect(commentIds).toContain(alphaComment.comment.id);

  expect(postIds).toContain(otherAlphaPost.post.id);
  expect(commentIds).toContain(otherAlphaComment.comment.id);
});

test("Get community for different casing on domain", async () => {
  const communityRes = await createCommunity(alpha).then(expectSuccess);
  expect(communityRes.community_view.community.name).toBeDefined();

  // A dupe check
  const prevName = communityRes.community_view.community.name;
  await jestLemmyError(
    () => createCommunity(alpha, prevName).then(expectFailure),
    new LemmyError("already_exists", statusBadRequest),
  );

  // Cache the community on beta, make sure it has the other fields
  const communityName = `${communityRes.community_view.community.name}@LEMMY-ALPHA:8541`;
  const betaCommunity = (
    await getCommunityByName(beta, communityName).then(expectSuccess)
  ).community_view;
  assertCommunityFederation(betaCommunity, communityRes.community_view);
});

test("User blocks instance, communities are hidden", async () => {
  // create community and post on beta
  const communityRes = await createCommunity(beta).then(expectSuccess);
  expect(communityRes.community_view.community.name).toBeDefined();
  const postRes = await createPost(
    beta,
    communityRes.community_view.community.id,
  ).then(expectSuccess);
  expect(postRes.post_view.post.id).toBeDefined();

  // fetch post to alpha
  const alphaPost = await resolvePost(alpha, postRes.post_view.post);
  expect(alphaPost?.post).toBeDefined();

  // post should be included in listing
  const listing = await getPosts(alpha, "all").then(expectSuccess);
  const listing_ids = listing.items.map(p => p.post.ap_id);
  expect(listing_ids).toContain(postRes.post_view.post.ap_id);

  // block the beta instance
  await userBlockInstanceCommunities(
    alpha,
    alphaPost!.community.instance_id,
    true,
  );

  // after blocking, post should not be in listing
  const listing2 = await getPosts(alpha, "all").then(expectSuccess);
  const listing_ids2 = listing2.items.map(p => p.post.ap_id);
  expect(listing_ids2.indexOf(postRes.post_view.post.ap_id)).toBe(-1);

  // unblock instance again
  await userBlockInstanceCommunities(
    alpha,
    alphaPost!.community.instance_id,
    false,
  );

  // post should be included in listing
  const listing3 = await getPosts(alpha, "all").then(expectSuccess);
  const listing_ids3 = listing3.items.map(p => p.post.ap_id);
  expect(listing_ids3).toContain(postRes.post_view.post.ap_id);
});

// TODO: this test keeps failing randomly in CI
test.skip("Community follower count is federated", async () => {
  // Follow the beta community from alpha
  const community = await createCommunity(beta).then(expectSuccess);
  const communityActorId = community.community_view.community.ap_id;
  let resolved = await resolveCommunity(alpha, communityActorId);
  if (!resolved?.community) {
    throw new Error("Missing beta community");
  }

  await followCommunity(alpha, true, resolved.community.id);
  let followed = await waitUntil(
    () => resolveCommunity(alpha, communityActorId),
    c => c?.community_actions?.follow_state == "accepted",
  );

  // Make sure there is 1 subscriber
  expect(followed?.community.subscribers).toBe(1);

  // Follow the community from gamma
  resolved = await resolveCommunity(gamma, communityActorId);
  if (!resolved?.community) {
    throw new Error("Missing beta community");
  }

  await followCommunity(gamma, true, resolved.community.id);
  followed = await waitUntil(
    () => resolveCommunity(gamma, communityActorId),
    c => c?.community_actions?.follow_state == "accepted",
  );

  // Make sure there are 2 subscribers
  expect(followed?.community?.subscribers).toBe(2);

  // Follow the community from delta
  resolved = await resolveCommunity(delta, communityActorId);
  if (!resolved?.community) {
    throw new Error("Missing beta community");
  }

  await followCommunity(delta, true, resolved.community.id);
  followed = await waitUntil(
    () => resolveCommunity(delta, communityActorId),
    c => c?.community_actions?.follow_state == "accepted",
  );
});

test("Dont receive community activities after unsubscribe", async () => {
  const communityRes = await createCommunity(alpha).then(expectSuccess);
  expect(communityRes.community_view.community.name).toBeDefined();
  expect(communityRes.community_view.community.subscribers).toBe(1);

  const betaCommunity = await resolveCommunity(
    beta,
    communityRes.community_view.community.ap_id,
  );
  assertCommunityFederation(betaCommunity, communityRes.community_view);

  // follow alpha community from beta
  await followCommunity(beta, true, betaCommunity!.community.id);

  // ensure that follower count was updated
  const communityRes1 = await getCommunity(
    alpha,
    communityRes.community_view.community.id,
  ).then(expectSuccess);
  expect(communityRes1.community_view.community.subscribers).toBe(2);

  // temporarily block alpha, so that it doesn't know about unfollow
  const allow_instance_params: AdminAllowInstanceParams = {
    instance: "lemmy-alpha",
    allow: false,
    reason: "allow",
  };
  await beta.adminAllowInstance(allow_instance_params);

  // unfollow
  await followCommunity(beta, false, betaCommunity!.community.id);

  // ensure that alpha still sees beta as follower
  const communityRes2 = await getCommunity(
    alpha,
    communityRes.community_view.community.id,
  ).then(expectSuccess);
  expect(communityRes2.community_view.community.subscribers).toBe(2);

  // unblock alpha
  allow_instance_params.allow = true;
  await beta.adminAllowInstance(allow_instance_params);

  // create a post, it shouldnt reach beta
  const postRes = await createPost(
    alpha,
    communityRes.community_view.community.id,
  ).then(expectSuccess);
  expect(postRes.post_view.post.id).toBeDefined();
  // await longDelay();

  const res = await searchPostLocal(beta, postRes.post_view.post);
  expect(res).toBeUndefined();
});

test("Fetch community, includes posts", async () => {
  const communityRes = await createCommunity(alpha).then(expectSuccess);
  expect(communityRes.community_view.community.name).toBeDefined();
  expect(communityRes.community_view.community.subscribers).toBe(1);

  const postRes = await createPost(
    alpha,
    communityRes.community_view.community.id,
  ).then(expectSuccess);
  expect(postRes.post_view.post).toBeDefined();

  const resolvedCommunity = await waitUntil(
    () => resolveCommunity(beta, communityRes.community_view.community.ap_id),
    c => c?.community.id != undefined,
  );
  const betaCommunity = resolvedCommunity;
  expect(betaCommunity?.community.ap_id).toBe(
    communityRes.community_view.community.ap_id,
  );

  const post_listing = await waitUntilSuccess(
    () => getPosts(beta, "all", betaCommunity?.community.id),
    p => p.items.length == 1,
  );
  expect(post_listing.items[0].post.ap_id).toBe(postRes.post_view.post.ap_id);
});

test("Content in local-only community doesn't federate", async () => {
  // create a community and set it local-only
  const communityRes = (await createCommunity(alpha).then(expectSuccess))
    .community_view.community;
  const form: EditCommunity = {
    community_id: communityRes.id,
    visibility: "local_only_public",
  };
  await editCommunity(alpha, form);

  // cant resolve the community from another instance
  await jestLemmyError(
    () => resolveFailure(beta, communityRes.ap_id),
    new LemmyError("resolve_object_failed", statusBadRequest),
    false,
  );

  // create a post, also cant resolve it
  const postRes = await createPost(alpha, communityRes.id).then(expectSuccess);
  await jestLemmyError(
    () => resolvePostFailure(beta, postRes.post_view.post),
    new LemmyError("resolve_object_failed", statusBadRequest),
    false,
  );
});

test("Remote mods can edit communities", async () => {
  const communityRes = await createCommunity(alpha).then(expectSuccess);

  const betaCommunity = await resolveCommunity(
    beta,
    communityRes.community_view.community.ap_id,
  );
  if (!betaCommunity?.community) {
    throw new Error("Missing beta community");
  }
  const betaOnAlpha = await resolvePerson(alpha, "lemmy_beta@lemmy-beta:8551");

  const form: AddModToCommunity = {
    community_id: communityRes.community_view.community.id,
    person_id: betaOnAlpha?.person.id as number,
    added: true,
  };
  await alpha.addModToCommunity(form);

  const form2: EditCommunity = {
    community_id: betaCommunity.community.id,
    sidebar: "Example sidebar",
  };

  await editCommunity(beta, form2);

  const communityId = communityRes.community_view.community.id;
  await waitUntilSuccess(
    () => getCommunity(alpha, communityId),
    c => c.community_view.community.sidebar == "Example sidebar",
  );
});

test("Remote mods can add mods", async () => {
  const alphaCommunity = await createCommunity(alpha).then(expectSuccess);

  const betaCommunity = await resolveCommunity(
    beta,
    alphaCommunity.community_view.community.ap_id,
  );
  if (!betaCommunity?.community) {
    throw new Error("Missing beta community");
  }
  const betaOnAlpha = await resolvePerson(alpha, "lemmy_beta@lemmy-beta:8551");
  const gammaOnBeta = await resolvePerson(beta, "lemmy_gamma@lemmy-gamma:8561");

  // Follow so we get activities
  await followCommunity(beta, true, betaCommunity.community.id);

  const form: AddModToCommunity = {
    community_id: alphaCommunity.community_view.community.id,
    person_id: betaOnAlpha?.person.id as number,
    added: true,
  };
  await alpha.addModToCommunity(form);

  await waitUntilSuccess(
    () => getCommunity(beta, betaCommunity.community.id),
    c => c.moderators.length == 2,
  );

  const form2: AddModToCommunity = {
    community_id: betaCommunity.community.id,
    person_id: gammaOnBeta?.person.id as number,
    added: true,
  };
  await beta.addModToCommunity(form2);

  await waitUntilSuccess(
    () => getCommunity(beta, betaCommunity.community.id),
    c => c.moderators.length == 3,
  );

  await waitUntilSuccess(
    () => getCommunity(alpha, alphaCommunity.community_view.community.id),
    c => c.moderators.length == 3,
  );
});

test("Adding and removing a mod is logged with the correct is_revert", async () => {
  const alphaCommunity = await createCommunity(alpha).then(expectSuccess);
  const alphaCommunityId = alphaCommunity.community_view.community.id;

  const betaCommunity = await resolveCommunity(
    beta,
    alphaCommunity.community_view.community.ap_id,
  );
  if (!betaCommunity?.community) {
    throw new Error("Missing beta community");
  }
  const betaCommunityId = betaCommunity.community.id;
  const betaOnAlpha = await resolvePerson(alpha, "lemmy_beta@lemmy-beta:8551");
  const betaOnAlphaId = betaOnAlpha?.person.id as number;

  // Follow so beta gets the Add / Remove activities
  await followCommunity(beta, true, betaCommunityId);

  // Newest mod add/remove entry for this community
  const latestModAdd = (api: typeof alpha, community_id: number) =>
    api
      .getModlog({ type_: "mod_add_to_community", community_id })
      .then(expectSuccess)
      .then(m => m.items[0]?.modlog);

  // Add beta as mod: logged locally by the API, and on beta by the federated Add
  await alpha
    .addModToCommunity({
      community_id: alphaCommunityId,
      person_id: betaOnAlphaId,
      added: true,
    })
    .then(expectSuccess);
  const alphaAdd = await latestModAdd(alpha, alphaCommunityId);
  expect(alphaAdd?.is_revert).toBe(false);
  const betaAdd = await waitUntil(
    () => latestModAdd(beta, betaCommunityId),
    m => m !== undefined,
  );
  expect(betaAdd?.is_revert).toBe(false);

  // Remove beta as mod: both sides must log it as a revert
  await alpha
    .addModToCommunity({
      community_id: alphaCommunityId,
      person_id: betaOnAlphaId,
      added: false,
    })
    .then(expectSuccess);
  const alphaRemove = await latestModAdd(alpha, alphaCommunityId);
  expect(alphaRemove?.id).not.toBe(alphaAdd?.id);
  expect(alphaRemove?.is_revert).toBe(true);
  const betaRemove = await waitUntil(
    () => latestModAdd(beta, betaCommunityId),
    m => m !== undefined && m.id !== betaAdd?.id,
  );
  expect(betaRemove?.is_revert).toBe(true);
});

test("Community name with non-ascii chars", async () => {
  const name = "това_ме_ядосва" + Math.random().toString().slice(2, 6);
  const communityRes = await createCommunity(alpha, name).then(expectSuccess);

  const betaCommunity1 = await resolveCommunity(
    beta,
    communityRes.community_view.community.ap_id,
  );
  expect(betaCommunity1?.community.name).toBe(name);

  const alphaCommunity2 = await getCommunityByName(alpha, name).then(
    expectSuccess,
  );
  expect(alphaCommunity2.community_view.community.name).toBe(name);

  const fediName = `${communityRes.community_view.community.name}@LEMMY-ALPHA:8541`;
  const betaCommunity2 = await getCommunityByName(beta, fediName).then(
    expectSuccess,
  );
  expect(betaCommunity2.community_view.community.name).toBe(name);

  const postRes = await createPost(beta, betaCommunity1!.community.id).then(
    expectSuccess,
  );

  const form: GetPosts = {
    community_name: fediName,
  };
  const posts = await beta.getPosts(form).then(expectSuccess);
  expect(posts.items.length).toBe(1);
  expect(posts.items[0].post.name).toBe(postRes.post_view.post.name);
});

test("Multi-community", async () => {
  // create multi
  const multiName = randomString(10);
  const res = await alpha
    .createMultiCommunity({ name: multiName })
    .then(expectSuccess);
  const myUser = await getMyUser(alpha).then(expectSuccess);
  expect(res.multi_community_view.multi.name).toBe(multiName);
  expect(res.multi_community_view.multi.ap_id).toBe(
    `http://lemmy-alpha:8541/m/${multiName}`,
  );
  expect(res.multi_community_view.owner.id).toBe(
    myUser.local_user_view.person.id,
  );

  // add initial community
  const community1 = (await createCommunity(alpha).then(expectSuccess))
    .community_view.community;
  const entryRes = await alpha
    .createMultiCommunityEntry({
      id: res.multi_community_view.multi.id,
      community_id: community1.id,
    })
    .then(expectSuccess);
  expect(entryRes.community_view.community.id).toBe(community1.id);

  // resolve over federation
  const betaMulti = await resolveMultiCommunity(
    beta,
    res.multi_community_view.multi.ap_id,
  );
  expect(betaMulti!.multi.ap_id).toBe(res.multi_community_view.multi.ap_id);

  // follow multi over federation
  const form: FollowMultiCommunity = {
    multi_community_id: betaMulti!.multi.id,
    follow: true,
  };
  await beta.followMultiCommunity(form);

  let betaRes = await waitUntilSuccess(
    () => beta.getMultiCommunity({ id: betaMulti!.multi.id }),
    m => m.communities.length >= 1,
  );
  expect(betaRes.communities[0].community.ap_id).toBe(community1.ap_id);

  const followed = await waitUntilSuccess(
    () => beta.listMultiCommunities({}),
    m => m.items.length >= 1,
  );
  expect(followed.items[0].multi.ap_id).toBe(betaMulti!.multi.ap_id);

  // add community to multi
  const community2 = await waitUntil(
    () => resolveBetaCommunity(alpha),
    c => !!c?.community.instance_id,
  );
  if (!community2) {
    throw new Error("Missing beta community");
  }

  const entryRes2 = await alpha
    .createMultiCommunityEntry({
      id: res.multi_community_view.multi.id,
      community_id: community2.community.id,
    })
    .then(expectSuccess);
  expect(entryRes2.community_view.community.id).toBe(community2.community.id);

  // federated to beta
  betaRes = await waitUntilSuccess(
    () => beta.getMultiCommunity({ id: betaMulti!.multi.id }),
    m => m.communities.length >= 2,
  );
  const ap_ids = betaRes.communities.map(c => c.community.ap_id);
  expect(ap_ids.includes(community2.community.ap_id)).toBeTruthy();

  const post = await createPost(alpha, community2.community.id).then(
    expectSuccess,
  );

  await waitUntilSuccess(
    () =>
      beta.getPosts({
        multi_community_id: betaRes.multi_community_view.multi.id,
      }),
    p => p.items.map(p => p.post.ap_id).includes(post.post_view.post.ap_id),
  );
});

test("Multi-community entry follows remote community as system account", async () => {
  // A private community on beta, so follows show up in its pending list
  // together with the person who sent them.
  const betaCommunity = (
    await createCommunity(beta, randomString(10), "private").then(expectSuccess)
  ).community_view.community;
  const alphaCommunity = await resolveCommunity(alpha, betaCommunity.ap_id);
  expect(alphaCommunity).toBeDefined();

  const multi = await alpha
    .createMultiCommunity({ name: randomString(10) })
    .then(expectSuccess);
  const multiId = multi.multi_community_view.multi.id;
  const alphaUser = await getMyUser(alpha).then(expectSuccess);

  await alpha
    .createMultiCommunityEntry({
      id: multiId,
      community_id: alphaCommunity!.community.id,
    })
    .then(expectSuccess);

  // The follow must come from alpha's system account, not the user who added
  // the entry.
  const pending = await waitUntilSuccess(
    () => listCommunityPendingFollows(beta),
    p => p.items.some(f => f.community.ap_id === betaCommunity.ap_id),
  );
  const follows = pending.items.filter(
    f => f.community.ap_id === betaCommunity.ap_id,
  );
  expect(follows.length).toBe(1);
  const follower = follows[0].person;
  expect(follower.ap_id).not.toBe(alphaUser.local_user_view.person.ap_id);
  expect(follower.ap_id.startsWith("http://lemmy-alpha:8541/")).toBe(true);
  expect(follower.bot_account).toBe(true);

  // Removing the entry must undo that same follow.
  await alpha
    .deleteMultiCommunityEntry({
      id: multiId,
      community_id: alphaCommunity!.community.id,
    })
    .then(expectSuccess);
  await waitUntilSuccess(
    () => listCommunityPendingFollows(beta),
    p => !p.items.some(f => f.community.ap_id === betaCommunity.ap_id),
  );
});

test("Removing a multi-community entry keeps the user's own subscription", async () => {
  // alpha user follows a beta community themselves
  const betaCommunity = (await createCommunity(beta).then(expectSuccess))
    .community_view.community;
  const alphaCommunity = await resolveCommunity(alpha, betaCommunity.ap_id);
  await followCommunity(alpha, true, alphaCommunity!.community.id);
  // beta counts its own creator plus the alpha user
  const subscribersBefore = (
    await getCommunity(beta, betaCommunity.id).then(expectSuccess)
  ).community_view.community.subscribers;
  expect(subscribersBefore).toBe(2);

  // add the same community to a multi-community, then remove it again
  const multi = await alpha
    .createMultiCommunity({ name: randomString(10) })
    .then(expectSuccess);
  const entry = {
    id: multi.multi_community_view.multi.id,
    community_id: alphaCommunity!.community.id,
  };
  await alpha.createMultiCommunityEntry(entry).then(expectSuccess);
  await alpha.deleteMultiCommunityEntry(entry).then(expectSuccess);

  // Activities from alpha to beta are delivered in order, so once this follow
  // is accepted, beta has processed everything sent by the calls above.
  const syncCommunity = (await createCommunity(beta).then(expectSuccess))
    .community_view.community;
  const alphaSync = await resolveCommunity(alpha, syncCommunity.ap_id);
  await followCommunity(alpha, true, alphaSync!.community.id);

  // Alpha still shows the user as subscribed...
  const alphaView = await getCommunity(
    alpha,
    alphaCommunity!.community.id,
  ).then(expectSuccess);
  expect(alphaView.community_view.community_actions?.follow_state).toBe(
    "accepted",
  );
  // ...so beta must still count them as a follower. Otherwise beta stops
  // sending this community's posts to alpha (after its follower cache expires,
  // up to an hour, which is why this checks the count instead of a new post).
  const betaView = await getCommunity(beta, betaCommunity.id).then(
    expectSuccess,
  );
  expect(betaView.community_view.community.subscribers).toBe(subscribersBefore);
});

test("Mark existing community as local-only, ensure it federates", async () => {
  const communityRes = await createCommunity(alpha).then(expectSuccess);
  expect(communityRes.community_view.community.name).toBeDefined();

  const community = communityRes.community_view.community;

  const betaCommunity = await resolveCommunity(beta, community.ap_id);
  assertCommunityFederation(betaCommunity, communityRes.community_view);

  await followCommunity(beta, true, betaCommunity!.community.id);
  await waitUntilSuccess(
    () => getCommunity(beta, betaCommunity!.community.id),
    g => g?.community_view.community_actions?.follow_state == "accepted",
  );

  const res = await editCommunity(alpha, {
    community_id: community.id,
    visibility: "local_only_private",
  }).then(expectSuccess);
  expect(res.community_view.community.visibility).toBe("local_only_private");

  await waitUntilSuccess(
    () => getCommunity(beta, betaCommunity!.community.id),
    g => g?.community_view.community?.deleted,
  );

  const res2 = await editCommunity(alpha, {
    community_id: community.id,
    visibility: "public",
  }).then(expectSuccess);
  expect(res2.community_view.community.visibility).toBe("public");

  await waitUntilSuccess(
    () => getCommunity(beta, betaCommunity!.community.id),
    g => !g?.community_view.community?.deleted,
  );
});

function checkCommunityReportName(
  rcv: ReportCombinedView,
  report: CommunityReport,
) {
  switch (rcv.type_) {
    case "community":
      return (
        rcv.community_report.original_community_name ===
        report.original_community_name
      );
    default:
      return false;
  }
}
