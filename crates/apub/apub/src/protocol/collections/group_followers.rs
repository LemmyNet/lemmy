use activitypub_federation::kinds::collection::{CollectionType, OrderedCollectionType};
use either::Either;
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GroupFollowers {
  pub(crate) id: Url,
  #[serde(with = "either::serde_untagged")]
  pub(crate) r#type: Either<CollectionType, OrderedCollectionType>,
  pub(crate) total_items: i32,
  // Remote follower lists are not needed to import the total, and may be omitted or paginated.
  #[serde(skip_deserializing)]
  pub(crate) items: Vec<()>,
}
