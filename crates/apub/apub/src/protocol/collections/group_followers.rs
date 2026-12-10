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

#[cfg(test)]
mod tests {
  use super::GroupFollowers;
  use pretty_assertions::assert_eq;
  use serde_json::{Map, Value, json};

  #[test]
  fn test_parse_mbin_followers() -> serde_json::Result<()> {
    let followers: GroupFollowers = serde_json::from_str(include_str!(
      "../../../assets/mbin/collections/group_followers.json"
    ))?;

    assert_eq!(
      followers.id.as_str(),
      "https://mbin.example/m/test/followers"
    );
    assert!(followers.r#type.is_right());
    assert_eq!(followers.total_items, 6);
    assert!(followers.items.is_empty());
    Ok(())
  }

  #[test]
  fn test_parse_followers_ignores_inline_items() -> serde_json::Result<()> {
    for kind in ["Collection", "OrderedCollection"] {
      for field in ["items", "orderedItems"] {
        for items in [
          None,
          Some(Value::Null),
          Some(json!([])),
          Some(json!(["https://mbin.example/u/follower"])),
          Some(json!([{
            "id": "https://mbin.example/u/follower",
            "type": "Person"
          }])),
        ] {
          let mut collection = Map::from_iter([
            (
              "id".to_string(),
              json!("https://mbin.example/m/test/followers"),
            ),
            ("type".to_string(), json!(kind)),
            ("totalItems".to_string(), json!(6)),
          ]);
          if let Some(items) = items {
            collection.insert(field.to_string(), items);
          }
          let followers: GroupFollowers = serde_json::from_value(Value::Object(collection))?;

          assert_eq!(followers.r#type.is_right(), kind == "OrderedCollection");
          assert_eq!(followers.total_items, 6);
          assert!(followers.items.is_empty());
        }
      }
    }
    Ok(())
  }

  #[test]
  fn test_parse_followers_rejects_invalid_metadata() {
    for kind in ["CollectionPage", "OrderedCollectionPage", "Person"] {
      let collection = json!({
        "id": "https://mbin.example/m/test/followers",
        "type": kind,
        "totalItems": 6,
        "items": []
      });
      assert!(serde_json::from_value::<GroupFollowers>(collection).is_err());
    }
    let missing_total = json!({
      "id": "https://mbin.example/m/test/followers",
      "type": "Collection",
      "items": []
    });
    assert!(serde_json::from_value::<GroupFollowers>(missing_total).is_err());
  }
}
