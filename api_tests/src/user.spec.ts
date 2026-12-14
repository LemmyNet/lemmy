jest.setTimeout(120000);

import { PersonView } from "lemmy-js-client/dist/types/PersonView";
import {
  alpha,
  beta,
  registerUser,
  resolvePerson,
  getSite,
  createPost,
  resolveCommunity,
  createComment,
  resolveBetaCommunity,
  deleteUser,
  saveUserSettingsFederated,
  setupLogins,
  alphaUrl,
  betaUrl,
  saveUserSettings,
  getPost,
  getComments,
  fetchFunction,
  alphaImage,
  unfollows,
  getMyUser,
  getPersonDetails,
  banPersonFromSite,
  statusUnauthorized,
  listPersonContent,
  password,
  jestLemmyError,
  statusBadRequest,
  randomString,
  expectSuccess,
  expectFailure,
  waitUntilSuccess,
  waitUntil,
} from "./shared";
import {
  EditSite,
  LemmyError,
  LemmyHttp,
  SaveUserSettings,
  UploadImage,
} from "lemmy-js-client";
import { GetPosts } from "lemmy-js-client/dist/types/GetPosts";

beforeAll(setupLogins);
afterAll(unfollows);

let apShortname: string;

function assertUserFederation(userOne?: PersonView, userTwo?: PersonView) {
  expect(userOne?.person.name).toBe(userTwo?.person.name);
  expect(userOne?.person.display_name).toBe(userTwo?.person.display_name);
  expect(userOne?.person.bio).toBe(userTwo?.person.bio);
  expect(userOne?.person.ap_id).toBe(userTwo?.person.ap_id);
  expect(userOne?.person.avatar).toBe(userTwo?.person.avatar);
  expect(userOne?.person.banner).toBe(userTwo?.person.banner);
  expect(userOne?.person.published_at).toBe(userTwo?.person.published_at);
}

test("Create user", async () => {
  const user = await registerUser(alpha, alphaUrl);

  const myUser = await getMyUser(user).then(expectSuccess);
  expect(myUser).toBeDefined();
  apShortname = `${myUser.local_user_view.person.name}@lemmy-alpha:8541`;
});

test("Set some user settings, check that they are federated", async () => {
  await saveUserSettingsFederated(alpha);
  const alphaPerson = await resolvePerson(alpha, apShortname);
  const betaPerson = await resolvePerson(beta, apShortname);
  assertUserFederation(alphaPerson, betaPerson);

  // Catches a bug where when only the person or local_user changed
  const form: SaveUserSettings = {
    theme: "test",
  };
  await saveUserSettings(beta, form);

  const my_user = await getMyUser(beta).then(expectSuccess);
  expect(my_user.local_user_view.local_user.theme).toBe("test");
});

test("Delete user", async () => {
  const user = await registerUser(alpha, alphaUrl);
  const user_profile = await getMyUser(user).then(expectSuccess);
  const person_id = user_profile.local_user_view.person.id;

  // make a local post and comment
  const alphaCommunity = await resolveCommunity(user, "main@lemmy-alpha:8541");
  if (!alphaCommunity) {
    throw new Error("Missing alpha community");
  }
  const localPost = (
    await createPost(user, alphaCommunity.community.id).then(expectSuccess)
  ).post_view.post;
  expect(localPost).toBeDefined();
  const localComment = (
    await createComment(user, localPost.id).then(expectSuccess)
  ).comment_view.comment;
  expect(localComment).toBeDefined();

  // make a remote post and comment
  const betaCommunity = await resolveBetaCommunity(user);
  if (!betaCommunity) {
    throw new Error("Missing beta community");
  }
  const remotePost = (
    await createPost(user, betaCommunity.community.id).then(expectSuccess)
  ).post_view.post;
  expect(remotePost).toBeDefined();
  const remoteComment = (
    await createComment(user, remotePost.id).then(expectSuccess)
  ).comment_view.comment;
  expect(remoteComment).toBeDefined();

  await deleteUser(user);

  // Wait, in order to make sure it federates
  await jestLemmyError(
    () => getMyUser(user).then(expectFailure),
    new LemmyError("incorrect_login", statusUnauthorized),
  );

  // User deletion runs as a background task, so wait for it to complete
  await waitUntil(
    () => getPersonDetails(user, person_id).then(expectFailure),
    e => e?.name === "not_found",
  );

  // check that posts and comments are marked as deleted on other instances.
  // use get methods to avoid refetching from origin instance
  const deletedLocalPost = await waitUntilSuccess(
    () => getPost(alpha, localPost.id),
    s => s.post_view.post.deleted,
  );
  expect(deletedLocalPost.post_view.post.deleted).toBe(true);
  // Make sure the remote post is deleted.
  // TODO this fails occasionally
  // Probably because it could return a not_found
  // await waitUntil(
  //   () => getPost(alpha, remotePost.id),
  //   p => p.post_view.post.deleted === true || p.post_view.post === undefined,
  // );
  await waitUntilSuccess(
    () => getComments(alpha, localComment.post_id),
    c => c.items[0].comment.deleted,
  );
  await waitUntilSuccess(
    () => alpha.getComment({ id: remoteComment.id }),
    c => c.comment_view.comment.deleted,
  );
  // User deletion runs as a background task, so wait for it to complete
  await waitUntil(
    () => getPersonDetails(user, remoteComment.creator_id).then(expectFailure),
    e => e?.name === "not_found",
  );
});

test("Requests with invalid auth should be treated as unauthenticated", async () => {
  const invalid_auth = new LemmyHttp(alphaUrl, {
    headers: { Authorization: "Bearer foobar" },
    fetchFunction,
  });
  await jestLemmyError(
    () => getMyUser(invalid_auth).then(expectFailure),
    new LemmyError("incorrect_login", statusUnauthorized),
  );
  const site = await getSite(invalid_auth).then(expectSuccess);
  expect(site.site_view).toBeDefined();

  const form: GetPosts = {};
  const posts = invalid_auth.getPosts(form).then(expectSuccess);
  expect((await posts).items).toBeDefined();
});

test("Create user with Arabic name", async () => {
  // less than actor_name_max_length
  const name = "تجريب" + Math.random().toString().slice(2, 10);
  const user = await registerUser(alpha, alphaUrl, name);

  const my_user = await getMyUser(user).then(expectSuccess);
  expect(my_user).toBeDefined();
  apShortname = `${my_user.local_user_view.person.name}@lemmy-alpha:8541`;

  const betaPerson1 = await resolvePerson(beta, apShortname);
  expect(betaPerson1!.person.name).toBe(name);

  const betaPerson2 = await getPersonDetails(beta, betaPerson1!.person.id).then(
    expectSuccess,
  );
  expect(betaPerson2.person_view.person.name).toBe(name);
});

test("Create user with accept-language", async () => {
  const edit: EditSite = {
    discussion_languages: [32],
  };
  await alpha.editSite(edit);

  const lemmy_http = new LemmyHttp(alphaUrl, {
    // https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Accept-Language#syntax
    headers: { "Accept-Language": "fr-CH, en;q=0.8, *;q=0.5" },
  });
  const user = await registerUser(lemmy_http, alphaUrl);

  const my_user = await getMyUser(user).then(expectSuccess);
  expect(my_user).toBeDefined();
  expect(my_user?.local_user_view.local_user.interface_language).toBe("fr");
  const site = await getSite(user).then(expectSuccess);
  const langs = site.all_languages
    .filter(a => my_user.discussion_languages.includes(a.id))
    .map(l => l.code)
    .sort();
  // should have languages from accept header, as well as "undetermined"
  // which is automatically enabled by backend
  expect(langs).toStrictEqual(["de", "en", "fr"]);
});

test("Set a new avatar, old avatar is deleted", async () => {
  const listMediaRes = await alphaImage.listMedia().then(expectSuccess);
  expect(listMediaRes.items.length).toBe(0);
  const upload_form1: UploadImage = {
    image: Buffer.from("test1"),
  };
  await alpha.uploadUserAvatar(upload_form1);
  const listMediaRes1 = await alphaImage.listMedia().then(expectSuccess);
  expect(listMediaRes1.items.length).toBe(1);

  const my_user1 = await alpha.getMyUser().then(expectSuccess);
  expect(my_user1.local_user_view.person.avatar).toBeDefined();

  const upload_form2: UploadImage = {
    image: Buffer.from("test2"),
  };
  await alpha.uploadUserAvatar(upload_form2);
  // make sure only the new avatar is kept
  const listMediaRes2 = await alphaImage.listMedia().then(expectSuccess);
  expect(listMediaRes2.items.length).toBe(1);

  // Upload that same form2 avatar, make sure it isn't replaced / deleted
  await alpha.uploadUserAvatar(upload_form2);
  // make sure only the new avatar is kept
  const listMediaRes3 = await alphaImage.listMedia().then(expectSuccess);
  expect(listMediaRes3.items.length).toBe(1);

  // make sure only the new avatar is kept
  const listMediaRes4 = await alphaImage.listMedia().then(expectSuccess);
  expect(listMediaRes4.items.length).toBe(1);

  // delete the avatar
  await alpha.deleteUserAvatar();
  // make sure only the new avatar is kept
  const listMediaRes5 = await alphaImage.listMedia().then(expectSuccess);
  expect(listMediaRes5.items.length).toBe(0);
  const my_user2 = await alpha.getMyUser().then(expectSuccess);
  expect(my_user2.local_user_view.person.avatar).toBeUndefined();
});

test("Make sure banned user can delete their account", async () => {
  const user = await registerUser(alpha, alphaUrl);
  const myUser = await getMyUser(user).then(expectSuccess);

  // make a local post
  const alphaCommunity = await resolveCommunity(user, "main@lemmy-alpha:8541");
  if (!alphaCommunity) {
    throw new Error("Missing alpha community");
  }
  const localPost = (
    await createPost(user, alphaCommunity.community.id).then(expectSuccess)
  ).post_view.post;
  const postId = localPost.id;
  expect(localPost).toBeDefined();

  // Ban the user, keep data
  const banUser = await banPersonFromSite(
    alpha,
    myUser.local_user_view.person.id,
    true,
    false,
  ).then(expectSuccess);
  expect(banUser.person_view.banned).toBe(true);

  // Make sure post is there
  const postAfterBan = await getPost(alpha, postId).then(expectSuccess);
  expect(postAfterBan.post_view.post.deleted).toBe(false);

  // Delete account
  const deleteAccount = await deleteUser(user);
  expect(deleteAccount).toBeDefined();

  // Make sure post is gone
  const postAfterDelete = await waitUntilSuccess(
    () => getPost(alpha, postId),
    s => s.post_view.post.deleted,
  );
  expect(postAfterDelete.post_view.post.deleted).toBe(true);
  expect(postAfterDelete.post_view.post.name).toBe("*Permanently Deleted*");
});

test("Admins can view and ban deleted accounts", async () => {
  const user = await registerUser(beta, betaUrl);
  const myUser = await getMyUser(user).then(expectSuccess);
  const apShortname = `${myUser.local_user_view.person.name}@lemmy-beta:8551`;
  const userOnAlpha = await resolvePerson(alpha, apShortname);

  const alphaCommunity = await resolveCommunity(user, "main@lemmy-alpha:8541");
  if (!alphaCommunity) {
    throw new Error("Missing alpha community");
  }

  // Make a post and then delete the account
  const postRes = await createPost(user, alphaCommunity.community.id).then(
    expectSuccess,
  );
  const deletedUser = await deleteUser(user, false);
  expect(deletedUser).toBeDefined();
  // Make sure the post is still visible
  const postAfterDelete = await getPost(beta, postRes.post_view.post.id).then(
    expectSuccess,
  );
  expect(postAfterDelete.post_view.post.deleted).toBe(false);

  // Ensure admins can still resolve the user
  const getDeletedUser = await getPersonDetails(
    beta,
    myUser.local_user_view.person.id,
  );
  expect(getDeletedUser).toBeDefined();

  // Make sure the delete federates
  await waitUntilSuccess(
    () => getPersonDetails(alpha, userOnAlpha!.person.id),
    p => p.person_view.person.deleted,
  );

  // Ban the user
  const banUser = await banPersonFromSite(
    beta,
    myUser.local_user_view.person.id,
    true,
    true,
  ).then(expectSuccess);
  expect(banUser.person_view.banned).toBe(true);
  // Make sure the post is removed
  const postAfterBan = await waitUntilSuccess(
    () => getPost(beta, postRes.post_view.post.id),
    s => s.post_view.post.removed,
  );
  expect(postAfterBan.post_view.post.removed).toBe(true);

  // Make sure the ban federates properly
  const getDeletedUserAlpha = await waitUntilSuccess(
    () => getPersonDetails(alpha, userOnAlpha!.person.id),
    p => p.person_view.banned,
  );
  // Make sure content removal also went through
  const userContent = await listPersonContent(
    alpha,
    getDeletedUserAlpha.person_view.person.id,
    "posts",
  ).then(expectSuccess);
  expect(userContent.items[0].post.removed).toBe(true);
});

test("Disallow remote admins to ban/remove local user", async () => {
  // Register user on alpha
  const user = await registerUser(alpha, alphaUrl);

  let myUser = await getMyUser(user).then(expectSuccess);
  const apShortname = `${myUser.local_user_view.person.name}@lemmy-alpha:8541`;

  // Create post in an alpha community
  const alphaCommunity = await resolveCommunity(user, "main@lemmy-alpha:8541");
  if (!alphaCommunity) {
    throw new Error("Missing alpha community");
  }

  const postRes = await createPost(user, alphaCommunity.community.id).then(
    expectSuccess,
  );

  // Resolve alpha user from beta
  const resolvedAlphaUserOnBeta = await resolvePerson(beta, apShortname);

  if (!resolvedAlphaUserOnBeta) {
    throw new Error("Could not resolve user on beta");
  }

  // Ban and delete user on alpha from beta as admin
  const banRemoveUser = await banPersonFromSite(
    beta,
    resolvedAlphaUserOnBeta.person.id,
    true,
    true,
  ).then(expectSuccess);

  // Give the ban time to federate to alpha
  await new Promise(resolve => setTimeout(resolve, 5000));

  // Make sure user on remote is banned
  expect(banRemoveUser.person_view.banned).toBe(true);
  // Banning a remote user does not mark them as deleted
  expect(banRemoveUser.person_view.person.deleted).toBe(false);

  // Make sure user on local remains unbanned and undeleted
  myUser = await getMyUser(user).then(expectSuccess);
  expect(myUser.local_user_view.banned).toBe(false);
  expect(myUser.local_user_view.person.deleted).toBe(false);

  // Make sure alpha's user local content is preserved
  const postAfterBan = await getPost(alpha, postRes.post_view.post.id).then(
    expectSuccess,
  );
  expect(postAfterBan.post_view.post.removed).toBe(false);
});

test("Make sure a denied user is given denial reason", async () => {
  const username = randomString(10);
  const appAnswer = "My application answer";
  const denyReason = "Bad application given";

  // Make registrations approval only
  await alpha.editSite({ registration_mode: "require_application" });

  // Create an account with an answer
  const login = await alpha
    .register({
      username,
      password,
      password_verify: password,
      show_nsfw: true,
      answer: appAnswer,
    })
    .then(expectSuccess);
  expect(login.registration_created).toBeTruthy();
  expect(login.jwt).toBeUndefined();

  // Try to login with a bad password first
  await jestLemmyError(
    () =>
      alpha
        .login({ username_or_email: username, password: "wrong_password" })
        .then(expectFailure),
    new LemmyError("incorrect_login", statusUnauthorized),
  );

  // Try to login without approval yet, should return is pending
  await jestLemmyError(
    () =>
      alpha
        .login({ username_or_email: username, password })
        .then(expectFailure),
    new LemmyError("registration_application_is_pending", statusBadRequest),
  );

  // Fetch the applications
  const apps = await alpha.listRegistrationApplications({}).then(expectSuccess);
  const app = apps.items[0];
  expect(apps.items.length).toBeGreaterThanOrEqual(1);
  expect(app.registration_application.answer).toBe(appAnswer);

  // Deny the application
  await alpha.approveRegistrationApplication({
    id: app.registration_application.id,
    approve: false,
    deny_reason: denyReason,
  });

  // Should give the denial reason in the error.
  await jestLemmyError(
    () =>
      alpha
        .login({ username_or_email: username, password })
        .then(expectFailure),
    new LemmyError("registration_denied", statusBadRequest, denyReason),
  );

  // Re-open alpha
  await alpha.editSite({ registration_mode: "open" });
});
