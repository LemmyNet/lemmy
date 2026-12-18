jest.setTimeout(120000);

import { CommunityView } from "lemmy-js-client/dist/types/CommunityView";
import {
  alpha,
  beta,
  gamma,
  delta,
  epsilon,
  setupLogins,
  createPost,
  editPost,
  featurePost,
  lockPost,
  resolvePost,
  likePost,
  followBeta,
  warnPost,
  resolveBetaCommunity,
  createComment,
  deletePost,
  removePost,
  getPost,
  unfollowRemotes,
  resolvePerson,
  banPersonFromSite,
  followCommunity,
  banPersonFromCommunity,
  reportPost,
  randomString,
  registerUser,
  unfollows,
  resolveCommunity,
  waitUntil,
  waitForPost,
  alphaUrl,
  loginUser,
  createCommunity,
  listReports,
  getMyUser,
  listNotifications,
  getModlog,
  statusNotFound,
  statusBadRequest,
  getSite,
  jestLemmyError,
  gammaUrl,
  sampleSite,
  expectSuccess,
  expectFailure,
  waitUntilSuccess,
  resolvePostFailure,
} from "./shared";
import { PostView } from "lemmy-js-client/dist/types/PostView";
import { AdminBlockInstanceParams } from "lemmy-js-client/dist/types/AdminBlockInstanceParams";
import {
  AddModToCommunity,
  EditSite,
  EditPost,
  PostReport,
  PostReportView,
  ReportCombinedView,
  ResolveObject,
  ResolvePostReport,
  LemmyError,
  ModlogView,
} from "lemmy-js-client";

let betaCommunity: CommunityView | undefined;

beforeAll(async () => {
  await setupLogins();
  betaCommunity = await resolveBetaCommunity(alpha);
  expect(betaCommunity).toBeDefined();

  // Hack: Force outgoing federation queue for beta to be created on epsilon,
  // otherwise report test fails
  const person = await resolvePerson(epsilon, "@lemmy_beta@lemmy-beta:8551");
  expect(person?.person).toBeDefined();
});

afterAll(unfollows);

async function assertPostFederation(
  postOne: PostView,
  postTwo: PostView,
  // TODO embed title fetching is not working rn
  // waitForMeta = true,
  waitForMeta = false,
) {
  // Link metadata is generated in background task and may not be ready yet at this time,
  // so wait for it explicitly. For removed posts we cant refetch anything.
  if (waitForMeta) {
    postOne = (await waitForPost(
      beta,
      postOne.post,
      res => res === null || !!res?.post.embed_title,
    ))!;
    postTwo = (await waitForPost(
      beta,
      postTwo.post,
      res => res === null || !!res?.post.embed_title,
    ))!;
  }

  expect(postOne?.post.ap_id).toBe(postTwo?.post.ap_id);
  expect(postOne?.post.name).toBe(postTwo?.post.name);
  expect(postOne?.post.body).toBe(postTwo?.post.body);
  // TODO url clears arent working
  // expect(postOne?.post.url).toBe(postTwo?.post.url);
  expect(postOne?.post.nsfw).toBe(postTwo?.post.nsfw);
  if (waitForMeta) {
    expect(postOne?.post.embed_title).toBe(postTwo?.post.embed_title);
    expect(postOne?.post.embed_description).toBe(
      postTwo?.post.embed_description,
    );
    expect(postOne?.post.embed_video_url).toBe(postTwo?.post.embed_video_url);
  }
  expect(postOne?.post.published_at).toBe(postTwo?.post.published_at);
  expect(postOne?.community.ap_id).toBe(postTwo?.community.ap_id);
  expect(postOne?.post.locked).toBe(postTwo?.post.locked);
  expect(postOne?.post.removed).toBe(postTwo?.post.removed);
  expect(postOne?.post.deleted).toBe(postTwo?.post.deleted);
}

test("Create a post", async () => {
  // Block alpha
  const block_instance_params: AdminBlockInstanceParams = {
    instance: "lemmy-alpha",
    block: true,
    reason: "block",
  };
  await epsilon.adminBlockInstance(block_instance_params);

  if (!betaCommunity) {
    throw Error("Missing beta community");
  }

  const postRes = await createPost(
    alpha,
    betaCommunity.community.id,
    sampleSite,
    "აშშ ითხოვს ირანს დაუყოვნებლივ გაანთავისუფლოს დაკავებული ნავთობის ტანკერი",
  ).then(expectSuccess);
  expect(postRes.post_view.post).toBeDefined();
  expect(postRes.post_view.community.local).toBe(false);
  expect(postRes.post_view.creator.local).toBe(true);
  expect(postRes.post_view.post.score).toBe(1);

  // Make sure that post is liked on beta
  const betaPost = await waitForPost(
    beta,
    postRes.post_view.post,
    res => res?.post.score === 1,
  );

  expect(betaPost).toBeDefined();
  expect(betaPost?.community.local).toBe(true);
  expect(betaPost?.creator.local).toBe(false);
  expect(betaPost?.post.score).toBe(1);
  await assertPostFederation(betaPost!, postRes.post_view);

  // Delta only follows beta, so it should not see an alpha ap_id
  await jestLemmyError(
    () => resolvePostFailure(delta, postRes.post_view.post),
    new LemmyError(
      "resolve_object_failed",
      statusBadRequest,
      'Domain "lemmy-alpha" is not in allowlist',
    ),
  );

  // Epsilon has alpha blocked, it should not see the alpha post
  await jestLemmyError(
    () => resolvePostFailure(epsilon, postRes.post_view.post),
    new LemmyError(
      "resolve_object_failed",
      statusBadRequest,
      'Domain "lemmy-alpha" is blocked',
    ),
  );

  // remove blocked instance
  block_instance_params.block = false;
  await epsilon.adminBlockInstance(block_instance_params);
});

test("Create a post in a non-existent community", async () => {
  await jestLemmyError(
    () => createPost(alpha, -2).then(expectFailure),
    new LemmyError("not_found", statusNotFound),
  );
});

test("Unlike a post", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }
  const postRes = await createPost(alpha, betaCommunity.community.id).then(
    expectSuccess,
  );
  const unlike = await likePost(alpha, undefined, postRes.post_view.post).then(
    expectSuccess,
  );
  expect(unlike.post_view.post.score).toBe(0);

  // Try to unlike it again, make sure it stays at 0
  const unlike2 = await likePost(alpha, undefined, postRes.post_view.post).then(
    expectSuccess,
  );
  expect(unlike2.post_view.post.score).toBe(0);

  // Make sure that post is unliked on beta
  const betaPost = await waitForPost(
    beta,
    postRes.post_view.post,
    post => post?.post.score === 0,
  );

  expect(betaPost).toBeDefined();
  expect(betaPost?.community.local).toBe(true);
  expect(betaPost?.creator.local).toBe(false);
  expect(betaPost?.post.score).toBe(0);
  await assertPostFederation(betaPost!, postRes.post_view);
});

test("Update a post", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }
  const postRes = await createPost(alpha, betaCommunity.community.id).then(
    expectSuccess,
  );
  const updatedName = "A jest test federated post, updated";
  const updatedPost = await editPost(alpha, postRes.post_view.post).then(
    expectSuccess,
  );
  expect(updatedPost.post_view.post.name).toBe(updatedName);
  expect(updatedPost.post_view.community.local).toBe(false);
  expect(updatedPost.post_view.creator.local).toBe(true);

  // Make sure that post is updated on beta
  const betaPost = await waitForPost(beta, updatedPost.post_view.post);
  expect(betaPost?.community.local).toBe(true);
  expect(betaPost?.creator.local).toBe(false);
  expect(betaPost?.post.name).toBe(updatedName);
  await assertPostFederation(betaPost!, updatedPost.post_view);

  // Make sure URL removal federates
  const updatePost2 = await editPost(alpha, postRes.post_view.post, "").then(
    expectSuccess,
  );
  expect(updatePost2.post_view.post.url).toBe(undefined);
  const betaPost2 = await waitUntilSuccess(
    () => getPost(beta, betaPost!.post.id),
    p => !p.post_view.post.url,
  );
  expect(betaPost2.post_view.post.url).toBe(undefined);

  // Make sure lemmy beta cannot update the post
  await jestLemmyError(
    () => editPost(beta, betaPost!.post).then(expectFailure),
    new LemmyError("no_post_edit_allowed", statusBadRequest),
  );
});

test("Sticky a post", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }
  const postRes = await createPost(alpha, betaCommunity.community.id).then(
    expectSuccess,
  );

  const betaPost1 = await waitForPost(beta, postRes.post_view.post);
  if (!betaPost1) {
    throw new Error("Missing beta post1");
  }
  const stickiedPostRes = await featurePost(beta, true, betaPost1.post).then(
    expectSuccess,
  );
  expect(stickiedPostRes.post_view.post.featured_community).toBe(true);

  // Make sure that post is stickied on beta
  const betaPost = await resolvePost(beta, postRes.post_view.post);
  expect(betaPost?.community.local).toBe(true);
  expect(betaPost?.creator.local).toBe(false);
  expect(betaPost?.post.featured_community).toBe(true);

  // Unsticky a post
  const unstickiedPost = await featurePost(beta, false, betaPost1.post).then(
    expectSuccess,
  );
  expect(unstickiedPost.post_view.post.featured_community).toBe(false);

  // Make sure that post is unstickied on beta
  const betaPost2 = await resolvePost(beta, postRes.post_view.post);
  expect(betaPost2?.community.local).toBe(true);
  expect(betaPost2?.creator.local).toBe(false);
  expect(betaPost2?.post.featured_community).toBe(false);

  // Make sure that gamma cannot sticky the post on beta
  const gammaPost = await resolvePost(gamma, postRes.post_view.post);
  if (!gammaPost) {
    throw new Error("Missing gamma post");
  }
  // This has been failing occasionally
  await featurePost(gamma, true, gammaPost.post);
  const betaPost3 = await resolvePost(beta, postRes.post_view.post);
  // expect(gammaTrySticky.post_view.post.featured_community).toBe(true);
  expect(betaPost3?.post.featured_community).toBe(false);
});

test("Collection of featured posts gets federated", async () => {
  // create a new community and feature a post
  const community = await createCommunity(alpha).then(expectSuccess);
  const post = await createPost(
    alpha,
    community.community_view.community.id,
  ).then(expectSuccess);
  const featuredPost = await featurePost(alpha, true, post.post_view.post).then(
    expectSuccess,
  );
  expect(featuredPost.post_view.post.featured_community).toBe(true);

  // fetch the community, ensure that post is also fetched and marked as featured
  const betaCommunity = await resolveCommunity(
    beta,
    community.community_view.community.ap_id,
  );
  expect(betaCommunity).toBeDefined();

  const betaPost = await waitForPost(
    beta,
    post.post_view.post,
    post => post?.post.featured_community === true,
  );
  expect(betaPost).toBeDefined();
});

test("Lock a post", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }
  await followCommunity(alpha, true, betaCommunity.community.id);
  await waitUntil(
    () => resolveBetaCommunity(alpha),
    c => c?.community_actions?.follow_state == "accepted",
  );

  const postRes = await createPost(alpha, betaCommunity.community.id).then(
    expectSuccess,
  );
  const betaPost1 = await waitForPost(beta, postRes.post_view.post);
  // Lock the post
  const lockedPostRes = await lockPost(beta, true, betaPost1!.post).then(
    expectSuccess,
  );
  expect(lockedPostRes.post_view.post.locked).toBe(true);

  // Make sure that post is locked on alpha
  const alphaPost1 = await waitForPost(
    alpha,
    postRes.post_view.post,
    post => !!post && post.post.locked,
  );

  // Try to make a new comment there, on alpha. For this we need to create a normal
  // user account because admins/mods can comment in locked posts.
  const user = await registerUser(alpha, alphaUrl);
  await jestLemmyError(
    () => createComment(user, alphaPost1!.post.id).then(expectFailure),
    new LemmyError("locked", statusBadRequest),
  );

  // Unlock a post
  const unlockedPost = await lockPost(beta, false, betaPost1!.post).then(
    expectSuccess,
  );
  expect(unlockedPost.post_view.post.locked).toBe(false);

  // Make sure that post is unlocked on alpha
  const alphaPost2 = await waitForPost(
    alpha,
    postRes.post_view.post,
    post => !!post && !post.post.locked,
  );
  expect(alphaPost2?.community.local).toBe(false);
  expect(alphaPost2?.creator.local).toBe(true);
  expect(alphaPost2?.post.locked).toBe(false);

  // Try to create a new comment, on alpha
  const commentAlpha = await createComment(user, alphaPost1!.post.id);
  expect(commentAlpha).toBeDefined();
});

test("Delete a post", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }

  const postRes = await createPost(alpha, betaCommunity.community.id).then(
    expectSuccess,
  );
  expect(postRes.post_view.post).toBeDefined();

  await waitForPost(beta, postRes.post_view.post, p => p?.post.id != undefined);

  const deletedPost = await deletePost(
    alpha,
    true,
    postRes.post_view.post,
  ).then(expectSuccess);
  // Make sure lemmy alpha sees post is deleted
  await waitUntilSuccess(
    () => getPost(alpha, postRes.post_view.post.id),
    p => p.post_view.post.deleted,
  );
  expect(deletedPost.post_view.post.name).toBe(postRes.post_view.post.name);

  // Make sure lemmy beta sees post is deleted
  // This will be undefined because of the tombstone
  await waitForPost(beta, postRes.post_view.post, p => p?.post == undefined);

  // Undelete
  const undeletedPost = await deletePost(
    alpha,
    false,
    postRes.post_view.post,
  ).then(expectSuccess);
  await waitUntilSuccess(
    () => getPost(alpha, postRes.post_view.post.id),
    p => !p.post_view.post.deleted,
  );

  // Make sure lemmy beta sees post is undeleted
  const betaPost2 = await waitForPost(
    beta,
    postRes.post_view.post,
    p => !!p && !p.post.deleted,
  );

  if (!betaPost2) {
    throw new Error("Missing beta post 2");
  }
  expect(betaPost2.post.deleted).toBe(false);
  await assertPostFederation(betaPost2, undeletedPost.post_view);

  // Make sure lemmy beta cannot delete the post
  await jestLemmyError(
    () => deletePost(beta, true, betaPost2.post).then(expectFailure),
    new LemmyError("no_post_edit_allowed", statusBadRequest),
  );
});

test("Remove a post from admin and community on different instance", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }

  const gammaCommunity = (
    await resolveCommunity(gamma, betaCommunity.community.ap_id)
  )?.community;
  if (!gammaCommunity) {
    throw new Error("Missing gamma community");
  }
  const postRes = await createPost(gamma, gammaCommunity.id).then(
    expectSuccess,
  );

  const alphaPost = await resolvePost(alpha, postRes.post_view.post);
  if (!alphaPost) {
    throw new Error("Missing alpha post");
  }
  const removedPost = await removePost(alpha, true, alphaPost.post).then(
    expectSuccess,
  );
  expect(removedPost.post_view.post.removed).toBe(true);
  expect(removedPost.post_view.post.name).toBe(postRes.post_view.post.name);

  // Make sure lemmy beta sees post is NOT removed
  const betaPost = await resolvePost(beta, postRes.post_view.post);
  if (!betaPost) {
    throw new Error("Missing beta post");
  }
  expect(betaPost.post.removed).toBe(false);

  // Undelete
  const undeletedPost = await removePost(alpha, false, alphaPost.post).then(
    expectSuccess,
  );
  expect(undeletedPost.post_view.post.removed).toBe(false);

  // Make sure lemmy beta sees post is undeleted
  const betaPost2 = await resolvePost(beta, postRes.post_view.post);
  expect(betaPost2?.post.removed).toBe(false);
  await assertPostFederation(betaPost2!, undeletedPost.post_view);
});

test("Remove a post from admin and community on same instance", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }
  await followBeta(alpha);
  const gammaCommunity = await resolveCommunity(
    gamma,
    betaCommunity.community.ap_id,
  );
  const postRes = await createPost(gamma, gammaCommunity!.community.id).then(
    expectSuccess,
  );
  expect(postRes.post_view.post).toBeDefined();
  // Get the id for beta
  const betaPost = await waitForPost(beta, postRes.post_view.post);
  expect(betaPost).toBeDefined();

  const alphaPost0 = await waitForPost(alpha, postRes.post_view.post);
  expect(alphaPost0).toBeDefined();

  // The beta admin removes it (the community lives on beta)
  const removePostRes = await removePost(beta, true, betaPost!.post).then(
    expectSuccess,
  );
  expect(removePostRes.post_view.post.removed).toBe(true);

  // Make sure lemmy alpha sees post is removed
  const alphaPost = await waitUntilSuccess(
    () => getPost(alpha, alphaPost0!.post.id),
    p => p?.post_view.post.removed,
  );
  expect(alphaPost?.post_view.post.removed).toBe(true);
  await assertPostFederation(
    alphaPost.post_view,
    removePostRes.post_view,
    false,
  );

  // Undelete
  const undeletedPost = await removePost(beta, false, betaPost!.post).then(
    expectSuccess,
  );
  expect(undeletedPost.post_view.post.removed).toBe(false);

  // Make sure lemmy alpha sees post is undeleted
  const alphaPost2 = await waitForPost(
    alpha,
    postRes.post_view.post,
    p => !!p && !p.post.removed,
  );
  expect(alphaPost2!.post.removed).toBe(false);
  await assertPostFederation(alphaPost2!, undeletedPost.post_view);
  await unfollowRemotes(alpha);
});

test("Search for a post", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }
  await unfollowRemotes(alpha);
  const postRes = await createPost(alpha, betaCommunity.community.id).then(
    expectSuccess,
  );
  expect(postRes.post_view.post).toBeDefined();

  const betaPost = await waitForPost(beta, postRes.post_view.post);
  expect(betaPost?.post.name).toBeDefined();
});

test("Enforce site ban federation for local user", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }

  // create a test user
  const alphaUserHttp = await registerUser(alpha, alphaUrl);
  const alphaUserPerson = (await getMyUser(alphaUserHttp).then(expectSuccess))
    .local_user_view.person;
  const alphaUserActorId = alphaUserPerson?.ap_id;
  if (!alphaUserActorId) {
    throw new Error("Missing alpha user actor id");
  }
  expect(alphaUserActorId).toBeDefined();
  await followBeta(alphaUserHttp);

  const alphaPerson = await resolvePerson(alphaUserHttp, alphaUserActorId);
  if (!alphaPerson) {
    throw new Error("Missing alpha person");
  }
  expect(alphaPerson).toBeDefined();

  // alpha makes post in beta community, it federates to beta instance
  const postRes1 = await createPost(
    alphaUserHttp,
    betaCommunity.community.id,
  ).then(expectSuccess);
  const searchBeta1 = await waitForPost(beta, postRes1.post_view.post);

  // ban alpha from its own instance
  const banAlpha = await banPersonFromSite(
    alpha,
    alphaPerson.person.id,
    true,
    true,
  ).then(expectSuccess);
  expect(banAlpha.person_view.banned).toBe(true);

  // alpha ban should be federated to beta
  const alphaUserOnBeta1 = await waitUntil(
    () => resolvePerson(beta, alphaUserActorId),
    res => res?.banned == true,
  );
  expect(alphaUserOnBeta1?.banned).toBe(true);

  // existing alpha post should be removed on beta
  let betaBanRes = await waitUntilSuccess(
    () => getPost(beta, searchBeta1!.post.id),
    s => s.post_view.post.removed,
  );
  expect(betaBanRes.post_view.post.removed).toBe(true);

  // Unban alpha
  const unBanAlpha = await banPersonFromSite(
    alpha,
    alphaPerson.person.id,
    false,
    true,
  ).then(expectSuccess);
  expect(unBanAlpha.person_view.banned).toBe(false);

  // existing alpha post should be restored on beta
  betaBanRes = await waitUntilSuccess(
    () => getPost(beta, searchBeta1!.post.id),
    s => !s.post_view.post.removed,
  );
  expect(betaBanRes.post_view.post.removed).toBe(false);

  // Login gets invalidated by ban, need to login again
  if (!alphaUserPerson) {
    throw new Error("Missing alpha person");
  }
  const newAlphaUserJwt = await loginUser(alpha, alphaUserPerson.name).then(
    expectSuccess,
  );
  alphaUserHttp.setHeaders({
    Authorization: "Bearer " + newAlphaUserJwt.jwt,
  });
  // alpha makes new post in beta community, it federates
  const postRes2 = await createPost(
    alphaUserHttp,
    betaCommunity.community.id,
  ).then(expectSuccess);
  await waitForPost(beta, postRes2.post_view.post);

  await unfollowRemotes(alpha);
});

test("Enforce site ban federation for federated user", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }

  // create a test user
  const alphaUserHttp = await registerUser(alpha, alphaUrl);
  const alphaUserPerson = (await getMyUser(alphaUserHttp).then(expectSuccess))
    .local_user_view.person;
  const alphaUserActorId = alphaUserPerson?.ap_id;
  if (!alphaUserActorId) {
    throw new Error("Missing alpha user actor id");
  }
  expect(alphaUserActorId).toBeDefined();
  await followBeta(alphaUserHttp);

  const alphaUserOnBeta2 = await resolvePerson(beta, alphaUserActorId);
  expect(alphaUserOnBeta2?.banned).toBe(false);

  if (!alphaUserOnBeta2?.person) {
    throw new Error("Missing alpha person");
  }

  // alpha makes post in beta community, it federates to beta instance
  const postRes1 = await createPost(
    alphaUserHttp,
    betaCommunity.community.id,
  ).then(expectSuccess);
  const searchBeta1 = await waitForPost(beta, postRes1.post_view.post);
  expect(searchBeta1?.post).toBeDefined();

  // Now ban and remove their data from beta
  const banAlphaOnBeta = await banPersonFromSite(
    beta,
    alphaUserOnBeta2.person.id,
    true,
    true,
  ).then(expectSuccess);
  expect(banAlphaOnBeta.person_view.banned).toBe(true);

  // existing alpha post should be removed on beta
  const betaRemovedPost = await waitUntilSuccess(
    () => getPost(beta, searchBeta1!.post.id),
    s => s.post_view.post.removed,
  );
  expect(betaRemovedPost.post_view.post.removed).toBe(true);

  // post should also be removed on alpha
  const alphaRemovedPost = await waitUntilSuccess(
    () => getPost(alpha, postRes1.post_view.post.id),
    s => s.post_view.post.removed,
  );
  expect(alphaRemovedPost.post_view.post.removed).toBe(true);

  // User should not be shown to be banned from alpha
  const alphaPerson2 = (await getMyUser(alphaUserHttp).then(expectSuccess))
    .local_user_view;
  expect(alphaPerson2.banned).toBe(false);

  // post to beta community is rejected
  await jestLemmyError(
    () =>
      createPost(alphaUserHttp, betaCommunity!.community.id).then(
        expectFailure,
      ),
    new LemmyError("site_ban", statusBadRequest),
  );

  await unfollowRemotes(alpha);
});

test("Home instance unban only restores content removed by its ban", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }

  // Create a user and a community on alpha, beta follows the community
  const alphaUserHttp = await registerUser(alpha, alphaUrl);
  const alphaUserPerson = (await getMyUser(alphaUserHttp).then(expectSuccess))
    .local_user_view.person;
  await followBeta(alphaUserHttp);
  const alphaCommunity = (await createCommunity(alpha).then(expectSuccess))
    .community_view.community;
  const alphaCommunityOnBeta = await resolveCommunity(
    beta,
    alphaCommunity.ap_id,
  );
  if (!alphaCommunityOnBeta) {
    throw new Error("Missing alpha community on beta");
  }
  await followCommunity(beta, true, alphaCommunityOnBeta.community.id);

  // User makes a post in the beta community, and two in the alpha community
  const betaCommPost = (
    await createPost(alphaUserHttp, betaCommunity.community.id).then(
      expectSuccess,
    )
  ).post_view.post;
  const alphaCommPost = (
    await createPost(alphaUserHttp, alphaCommunity.id).then(expectSuccess)
  ).post_view.post;
  const spamPost = (
    await createPost(alphaUserHttp, alphaCommunity.id).then(expectSuccess)
  ).post_view.post;
  const betaCommPostOnBeta = await waitForPost(beta, betaCommPost);
  const alphaCommPostOnBeta = await resolvePost(beta, alphaCommPost);
  const spamPostOnBeta = await resolvePost(beta, spamPost);
  if (!betaCommPostOnBeta || !alphaCommPostOnBeta || !spamPostOnBeta) {
    throw new Error("Missing posts on beta");
  }

  // Alpha admin removes the spam post, without banning the user
  await removePost(alpha, true, spamPost).then(expectSuccess);
  await waitUntilSuccess(
    () => getPost(beta, spamPostOnBeta.post.id),
    s => s.post_view.post.removed,
  );

  // Beta bans the user and removes their content
  const alphaUserOnBeta = await resolvePerson(beta, alphaUserPerson.ap_id);
  if (!alphaUserOnBeta) {
    throw new Error("Missing alpha user on beta");
  }
  await banPersonFromSite(beta, alphaUserOnBeta.person.id, true, true).then(
    expectSuccess,
  );

  // Make sure the post in the beta community is removed on both instances
  await waitUntilSuccess(
    () => getPost(beta, betaCommPostOnBeta.post.id),
    s => s.post_view.post.removed,
  );
  await waitUntilSuccess(
    () => getPost(alpha, betaCommPost.id),
    s => s.post_view.post.removed,
  );
  // The beta ban doesn't affect the alpha community on alpha
  const alphaCommPostOnAlpha = await getPost(alpha, alphaCommPost.id).then(
    expectSuccess,
  );
  expect(alphaCommPostOnAlpha.post_view.post.removed).toBe(false);

  // Alpha bans its own user and removes their content
  await banPersonFromSite(alpha, alphaUserPerson.id, true, true).then(
    expectSuccess,
  );
  await waitUntilSuccess(
    () => getPost(alpha, alphaCommPost.id),
    s => s.post_view.post.removed,
  );

  // Alpha unbans the user and restores their content
  await banPersonFromSite(alpha, alphaUserPerson.id, false, true).then(
    expectSuccess,
  );

  // Make sure the post removed by the alpha ban is restored on alpha
  await waitUntilSuccess(
    () => getPost(alpha, alphaCommPost.id),
    s => !s.post_view.post.removed,
  );
  // The user is still banned from beta, so the post in the beta community stays removed
  const betaCommPostOnAlphaRes = await getPost(alpha, betaCommPost.id).then(
    expectSuccess,
  );
  expect(betaCommPostOnAlphaRes.post_view.post.removed).toBe(true);
  // The spam post was removed before the ban, so it stays removed
  const spamPostOnAlphaRes = await getPost(alpha, spamPost.id).then(
    expectSuccess,
  );
  expect(spamPostOnAlphaRes.post_view.post.removed).toBe(true);

  // Beta unbans the user and restores their content
  await banPersonFromSite(beta, alphaUserOnBeta.person.id, false, true).then(
    expectSuccess,
  );

  // Make sure both posts are restored on beta. The beta ban also removed the post in the alpha
  // community, as a local ban removes all content of the user on that instance.
  await waitUntilSuccess(
    () => getPost(beta, betaCommPostOnBeta.post.id),
    s => !s.post_view.post.removed,
  );
  await waitUntilSuccess(
    () => getPost(beta, alphaCommPostOnBeta.post.id),
    s => !s.post_view.post.removed,
  );
  // Make sure the post in the beta community is restored on alpha too
  await waitUntilSuccess(
    () => getPost(alpha, betaCommPost.id),
    s => !s.post_view.post.removed,
  );

  // The spam post stays removed on both instances
  const spamPostOnAlphaRes2 = await getPost(alpha, spamPost.id).then(
    expectSuccess,
  );
  expect(spamPostOnAlphaRes2.post_view.post.removed).toBe(true);
  const spamPostOnBetaRes = await getPost(beta, spamPostOnBeta.post.id).then(
    expectSuccess,
  );
  expect(spamPostOnBetaRes.post_view.post.removed).toBe(true);

  await followCommunity(beta, false, alphaCommunityOnBeta.community.id);
  await unfollowRemotes(alpha);
});

test("Enforce community ban for federated user", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }
  await followBeta(alpha);
  const alphaShortname = `@lemmy_alpha@lemmy-alpha:8541`;
  const alphaPerson = await resolvePerson(beta, alphaShortname);
  if (!alphaPerson) {
    throw new Error("Missing alpha person");
  }
  expect(alphaPerson).toBeDefined();

  // make a post in beta, it goes through
  const postRes1 = await createPost(alpha, betaCommunity.community.id).then(
    expectSuccess,
  );
  const searchBeta1 = await waitForPost(beta, postRes1.post_view.post);
  expect(searchBeta1?.post).toBeDefined();

  // ban alpha from beta community
  const banAlpha = await banPersonFromCommunity(
    beta,
    alphaPerson.person.id,
    searchBeta1!.community.id,
    true,
    true,
  );
  expect(banAlpha).toBeDefined();

  // ensure that the post by alpha got removed
  const removePostRes = await waitUntilSuccess(
    () => getPost(alpha, postRes1.post_view.post.id),
    s => s.post_view.post.removed,
  );
  expect(removePostRes.post_view.post.removed).toBe(true);
  expect(removePostRes.post_view.creator_banned_from_community).toBe(true);
  expect(
    removePostRes.community_view.community_actions?.received_ban_at,
  ).toBeDefined();

  // Alpha tries to make post on beta, but it fails because of ban
  await jestLemmyError(
    () => createPost(alpha, betaCommunity!.community.id).then(expectFailure),
    new LemmyError("person_is_banned_from_community", statusBadRequest),
  );

  // Unban alpha
  const unBanAlpha = await banPersonFromCommunity(
    beta,
    alphaPerson.person.id,
    searchBeta1!.community.id,
    false,
    false,
  );
  expect(unBanAlpha).toBeDefined();

  // Check that unban was federated to alpha
  await waitUntilSuccess(
    () => getModlog(alpha),
    m =>
      m.items[0].modlog.kind == "mod_ban_from_community" &&
      m.items[0].modlog.is_revert == true,
  );

  const postRes3 = await createPost(alpha, betaCommunity.community.id).then(
    expectSuccess,
  );
  expect(postRes3.post_view.post).toBeDefined();
  expect(postRes3.post_view.community.local).toBe(false);
  expect(postRes3.post_view.creator.local).toBe(true);
  expect(postRes3.post_view.post.score).toBe(1);

  // Make sure that post makes it to beta community
  const postRes4 = await waitForPost(beta, postRes3.post_view.post);
  expect(postRes4?.post).toBeDefined();
  expect(postRes4?.creator_banned).toBe(false);

  await unfollowRemotes(alpha);
});

test("A and G subscribe to B (center) A posts, it gets announced to G", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }
  await followBeta(alpha);

  const postRes = await createPost(alpha, betaCommunity.community.id).then(
    expectSuccess,
  );
  expect(postRes.post_view.post).toBeDefined();

  const betaPost = await resolvePost(gamma, postRes.post_view.post);
  expect(betaPost?.post.name).toBeDefined();
  await unfollowRemotes(alpha);
});

test("Report a post", async () => {
  // Create post from alpha
  const alphaCommunity = await resolveBetaCommunity(alpha);
  await followBeta(alpha);
  const alphaPost = await createPost(alpha, alphaCommunity!.community.id).then(
    expectSuccess,
  );
  expect(alphaPost.post_view.post).toBeDefined();

  // add remote mod on epsilon
  await followBeta(epsilon);

  const betaCommunity = await resolveBetaCommunity(beta);
  const epsilonUser = await resolvePerson(
    beta,
    "@lemmy_epsilon@lemmy-epsilon:8581",
  );
  const mod_params: AddModToCommunity = {
    community_id: betaCommunity!.community.id,
    person_id: epsilonUser!.person.id,
    added: true,
  };
  const res = await beta.addModToCommunity(mod_params).then(expectSuccess);
  expect(res.moderators.length).toBe(2);

  // Send report from gamma
  const gammaPost = await resolvePost(gamma, alphaPost.post_view.post);
  const gammaReport = (
    await reportPost(gamma, gammaPost!.post.id, randomString(10)).then(
      expectSuccess,
    )
  ).post_report_view.post_report;
  expect(gammaReport).toBeDefined();

  // Report was federated to community instance
  const betaReport = (
    (await waitUntil(
      () =>
        listReports(beta)
          .then(expectSuccess)
          .then(p =>
            p.items.find(r => {
              return checkPostReportName(r, gammaReport);
            }),
          ),
      res => !!res,
    ))! as PostReportView
  ).post_report;
  expect(betaReport).toBeDefined();
  expect(betaReport.resolved).toBe(false);
  expect(betaReport.original_post_name).toBe(gammaReport.original_post_name);
  //expect(betaReport.original_post_url).toBe(gammaReport.original_post_url);
  expect(betaReport.original_post_body).toBe(gammaReport.original_post_body);
  expect(betaReport.reason).toBe(gammaReport.reason);
  await unfollowRemotes(alpha);

  // Report was federated to poster's instance. Alpha is not a community mod and doesnt see
  // the report by default, so we need to pass show_mod_reports = true.
  const alphaReport = (
    (await waitUntil(
      () =>
        listReports(alpha, true)
          .then(expectSuccess)
          .then(p =>
            p.items.find(r => {
              return checkPostReportName(r, gammaReport);
            }),
          ),
      res => !!res,
    ))! as PostReportView
  ).post_report;
  expect(alphaReport).toBeDefined();
  expect(alphaReport.resolved).toBe(false);
  expect(alphaReport.original_post_name).toBe(gammaReport.original_post_name);
  //expect(alphaReport.original_post_url).toBe(gammaReport.original_post_url);
  expect(alphaReport.original_post_body).toBe(gammaReport.original_post_body);
  expect(alphaReport.reason).toBe(gammaReport.reason);

  // Report was federated to remote mod instance
  const epsilonReport = (
    (await waitUntil(
      () =>
        listReports(epsilon)
          .then(expectSuccess)
          .then(p =>
            p.items.find(r => {
              return checkPostReportName(r, gammaReport);
            }),
          ),
      res => !!res,
    ))! as PostReportView
  ).post_report;
  expect(epsilonReport).toBeDefined();
  expect(epsilonReport.resolved).toBe(false);
  expect(epsilonReport.original_post_name).toBe(gammaReport.original_post_name);

  // Resolve report as remote mod
  const resolve_params: ResolvePostReport = {
    report_id: epsilonReport.id,
    resolved: true,
  };
  const resolve = await epsilon
    .resolvePostReport(resolve_params)
    .then(expectSuccess);
  expect(resolve.post_report_view.post_report.resolved).toBeTruthy();

  // Report should be marked resolved on community instance
  const resolvedReport = (
    (await waitUntil(
      () =>
        listReports(beta)
          .then(expectSuccess)
          .then(p =>
            p.items.find(r => {
              return checkPostReportName(r, gammaReport) && !!r.resolver;
            }),
          ),
      res => !!res,
    ))! as PostReportView
  ).post_report;
  expect(resolvedReport).toBeDefined();
  expect(resolvedReport.resolved).toBe(true);
});

test("Fetch post via redirect", async () => {
  await followBeta(alpha);
  const alphaPost = await createPost(alpha, betaCommunity!.community.id).then(
    expectSuccess,
  );
  expect(alphaPost.post_view.post).toBeDefined();
  // Make sure that post is liked on beta
  const betaPost = await waitForPost(
    beta,
    alphaPost.post_view.post,
    res => res?.post.score === 1,
  );

  expect(betaPost).toBeDefined();
  expect(betaPost?.post?.ap_id).toBe(alphaPost.post_view.post.ap_id);

  // Fetch post from url on beta instance instead of ap_id
  const q = `http://lemmy-beta:8551/post/${betaPost!.post.id}`;
  const form: ResolveObject = {
    q,
  };
  const gammaPost = await gamma
    .resolveObject(form)
    .then(expectSuccess)
    .then(a => (a?.type_ == "post" ? a : undefined));

  expect(gammaPost).toBeDefined();
  expect(gammaPost?.post.ap_id).toBe(alphaPost.post_view.post.ap_id);
  await unfollowRemotes(alpha);
});

test("Block post that contains banned URL", async () => {
  const editSiteForm: EditSite = {
    blocked_urls: ["https://evil.com/"],
  };

  await epsilon.editSite(editSiteForm);

  await waitUntilSuccess(
    () => epsilon.getSite(),
    s => s.blocked_urls.length == 1,
  );

  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }

  await jestLemmyError(
    () =>
      createPost(epsilon, betaCommunity!.community.id, "https://evil.com").then(
        expectFailure,
      ),
    new LemmyError("blocked_url", statusBadRequest),
  );

  // Later tests need this to be empty
  editSiteForm.blocked_urls = [];
  await epsilon.editSite(editSiteForm);
});

test("Fetch post with redirect", async () => {
  const alphaPost = await createPost(alpha, betaCommunity!.community.id).then(
    expectSuccess,
  );
  expect(alphaPost.post_view.post).toBeDefined();

  // beta fetches from alpha as usual
  const betaPost = await resolvePost(beta, alphaPost.post_view.post);
  expect(betaPost?.post).toBeDefined();

  // gamma fetches from beta, and gets redirected to alpha
  const gammaPost = await resolvePost(gamma, betaPost!.post);
  expect(gammaPost?.post).toBeDefined();

  // fetch remote object from local url, which redirects to the original url
  const form: ResolveObject = {
    q: `http://lemmy-gamma:8561/post/${gammaPost?.post.id}`,
  };
  const gammaPost2 = await gamma
    .resolveObject(form)
    .then(expectSuccess)
    .then(a => (a?.type_ == "post" ? a : undefined));

  expect(gammaPost2?.post).toBeDefined();
});

test("Mention beta from alpha post body", async () => {
  if (!betaCommunity) throw Error("no community");
  const mentionContent = "A test mention of @lemmy_beta@lemmy-beta:8551";

  const postOnAlphaRes = await createPost(
    alpha,
    betaCommunity.community.id,
    undefined,
    mentionContent,
  ).then(expectSuccess);

  expect(postOnAlphaRes.post_view.post.body).toBeDefined();
  expect(postOnAlphaRes.post_view.community.local).toBe(false);
  expect(postOnAlphaRes.post_view.creator.local).toBe(true);
  expect(postOnAlphaRes.post_view.post.score).toBe(1);

  // get beta's localized copy of the alpha post
  const betaPost = await waitForPost(beta, postOnAlphaRes.post_view.post);
  if (!betaPost) {
    throw new Error("unable to locate post on beta");
  }
  expect(betaPost.post.ap_id).toBe(postOnAlphaRes.post_view.post.ap_id);
  expect(betaPost.post.name).toBe(postOnAlphaRes.post_view.post.name);
  await assertPostFederation(betaPost, postOnAlphaRes.post_view);

  const mentionsRes = await waitUntilSuccess(
    () => listNotifications(beta, "mention"),
    m => !!m.items[0],
  );

  const firstMention = mentionsRes.items[0].data as PostView;
  expect(firstMention.post.body).toBeDefined();
  expect(firstMention.community.local).toBe(true);
  expect(firstMention.creator.local).toBe(false);
  expect(firstMention.post.score).toBe(1);
});

test("Rewrite markdown links", async () => {
  const community = await resolveBetaCommunity(beta);

  // create a post
  const postRes1 = await createPost(beta, community!.community.id).then(
    expectSuccess,
  );

  // link to this post in markdown
  const postRes2 = await createPost(
    beta,
    community!.community.id,
    sampleSite,
    `[link](${postRes1.post_view.post.ap_id})\n${postRes1.post_view.post.ap_id}\n`,
  ).then(expectSuccess);
  expect(postRes2.post_view.post).toBeDefined();
  const originalLink = `http://lemmy-beta:8551/post/${postRes1?.post_view.post.id}`;
  expect(postRes2.post_view.post.body).toBe(
    `[link](${originalLink})\n${originalLink}\n`,
  );

  // fetch post from the other instance
  const alphaPost2 = await resolvePost(alpha, postRes2.post_view.post);
  const alphaPost1 = await resolvePost(alpha, postRes1.post_view.post);

  // remote markdown link is replaced with local link
  const rewrittenLink = `http://lemmy-alpha:8541/post/${alphaPost1?.post.id}`;
  expect(alphaPost2?.post.body).toBe(
    `[link](${rewrittenLink})\n${rewrittenLink}\n`,
  );
});

test("Don't allow NSFW posts on instances that disable it", async () => {
  // Disallow NSFW on gamma
  const editSiteForm: EditSite = {
    nsfw_content_disallowed: true,
  };
  await gamma.editSite(editSiteForm);

  // Wait for cache on Gamma's LocalSite
  await waitUntilSuccess(
    () => getSite(gamma),
    s => s.site_view.local_site.nsfw_content_disallowed,
  );

  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }

  // Make a NSFW post
  const postRes = await createPost(beta, betaCommunity.community.id).then(
    expectSuccess,
  );
  const form: EditPost = {
    nsfw: true,
    post_id: postRes.post_view.post.id,
  };
  const updatePost = await beta.editPost(form).then(expectSuccess);

  // Gamma reject resolving the post
  await jestLemmyError(
    () => resolvePostFailure(gamma, updatePost.post_view.post),
    new LemmyError("resolve_object_failed", statusBadRequest, "NsfwNotAllowed"),
  );

  // Local users can't create NSFW post on Gamma
  const gammaCommunity = await resolveCommunity(
    gamma,
    betaCommunity.community.ap_id,
  );
  if (!gammaCommunity) {
    throw new Error("Missing gamma community");
  }
  const gammaPost = await createPost(gamma, gammaCommunity.community.id).then(
    expectSuccess,
  );
  const form2: EditPost = {
    nsfw: true,
    post_id: gammaPost.post_view.post.id,
  };
  await jestLemmyError(
    () => gamma.editPost(form2).then(expectFailure),
    new LemmyError("nsfw_not_allowed", statusBadRequest),
  );
});

test("Plugin test", async () => {
  const community = await createCommunity(epsilon).then(expectSuccess);
  const postRes1 = await createPost(
    epsilon,
    community.community_view.community.id,
    sampleSite,
    randomString(10),
    "Rust",
  ).then(expectSuccess);
  expect(postRes1.post_view.post.name).toBe("Go");

  await jestLemmyError(
    () =>
      createPost(
        epsilon,
        community.community_view.community.id,
        sampleSite,
        randomString(10),
        "Java",
      ).then(expectFailure),
    new LemmyError("plugin_error", statusBadRequest, "We dont talk about Java"),
  );
});

test("Admin removes post from local user in remote community", async () => {
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }

  // Register new user and make a post
  const user = await registerUser(gamma, gammaUrl);
  const gammaCommunity = (
    await resolveCommunity(gamma, betaCommunity.community.ap_id)
  )?.community;
  if (!gammaCommunity) {
    throw new Error("Missing gamma community");
  }
  const postRes = await createPost(user, gammaCommunity.id).then(expectSuccess);

  // Wait for federation
  await waitUntil(
    () => resolvePost(beta, postRes.post_view.post),
    p => p !== undefined,
  );

  // Admin on same instance as user removes it
  const removedPost = await removePost(
    gamma,
    true,
    postRes.post_view.post,
  ).then(expectSuccess);
  expect(removedPost.post_view.post.removed).toBe(true);
  expect(removedPost.post_view.post.name).toBe(postRes.post_view.post.name);

  // Make sure post is also removed in the community
  await waitUntil(
    () => resolvePost(beta, postRes.post_view.post),
    p => p !== undefined && p.post.removed,
  );

  // Restore post
  const undeletedPost = await removePost(
    gamma,
    false,
    postRes.post_view.post,
  ).then(expectSuccess);
  await waitUntilSuccess(
    () => getPost(gamma, postRes.post_view.post.id),
    p => p !== undefined && !p.post_view.post.removed,
  );
  expect(undeletedPost.post_view.post.removed).toBe(false);

  // Make sure post is also restored in community
  await waitUntil(
    () => resolvePost(beta, postRes.post_view.post),
    p => p !== undefined && !p.post.removed,
  );
});

test("Warn about a post", async () => {
  // Create post from alpha
  const alphaCommunity = await resolveBetaCommunity(alpha);
  await followBeta(alpha);
  const alphaPost = await createPost(alpha, alphaCommunity!.community.id).then(
    expectSuccess,
  );
  expect(alphaPost.post_view.post).toBeDefined();

  // Send warning from mod on beta
  const betaPost = await resolvePost(beta, alphaPost.post_view.post);
  const reason = randomString(10);
  const betaWarning = await warnPost(beta, betaPost!.post.id, reason).then(
    expectSuccess,
  );
  expect(betaWarning.post_view.post.ap_id).toBe(alphaPost.post_view.post.ap_id);

  // Warning was federated to user instance
  const notifsRes = await waitUntilSuccess(
    () => listNotifications(alpha, "mod_action"),
    r => r.items.length > 0,
  );
  const warningNotification = notifsRes.items.find(
    r =>
      r.data.type_ == "mod_action" &&
      r.data.modlog.kind == "mod_warn_post" &&
      r.data.target_post?.ap_id === alphaPost.post_view.post.ap_id,
  );
  if (!warningNotification) throw Error("Modlog entry for warning not found");

  const warningNotificationData = warningNotification.data as ModlogView;
  expect(warningNotificationData.modlog.reason).toBe(reason);
  const myUser = await getMyUser(beta).then(expectSuccess);
  expect(warningNotificationData.moderator?.ap_id).toBe(
    myUser.local_user_view.person.ap_id,
  );
});

function checkPostReportName(rcv: ReportCombinedView, report: PostReport) {
  switch (rcv.type_) {
    case "post":
      return rcv.post_report.original_post_name === report.original_post_name;
    default:
      return false;
  }
}
