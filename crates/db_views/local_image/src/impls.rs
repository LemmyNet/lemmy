use crate::LocalImageView;
use chrono::{DateTime, Utc};
use diesel::{ExpressionMethods, QueryDsl, SelectableHelper};
use diesel_async::RunQueryDsl;
use i_love_jesus::{CursorKeysModule, SortDirection};
use lemmy_db_schema::utils::limit_fetch;
use lemmy_db_schema_file::{
  PersonId,
  schema::{local_image, person, post},
};
use lemmy_diesel_utils::{
  connection::{DbPool, get_conn},
  pagination::{
    CursorData,
    PagedResponse,
    PaginationCursor,
    PaginationCursorConversion,
    paginate_response,
  },
};
use lemmy_utils::error::{LemmyErrorExt, LemmyErrorType, LemmyResult};

#[derive(CursorKeysModule)]
#[diesel(table_name = local_image)]
#[cursor_keys_module(name = key)]
pub struct LocalImageCursor {
  pub pictrs_alias: String,
  pub published_at: DateTime<Utc>,
}

impl LocalImageView {
  #[diesel::dsl::auto_type(no_type_alias)]
  fn joins() -> _ {
    local_image::table
      .inner_join(person::table)
      .left_join(post::table)
  }

  pub async fn get_all_paged_by_person_id(
    pool: &mut DbPool<'_>,
    person_id: PersonId,
    cursor_data: Option<PaginationCursor>,
    limit: Option<i64>,
  ) -> LemmyResult<PagedResponse<Self>> {
    let limit = limit_fetch(limit, None)?;

    let query = Self::joins()
      .filter(local_image::person_id.eq(person_id))
      .select(Self::as_select())
      .limit(limit)
      .into_boxed();

    let paginated_query = Self::paginate(query, &cursor_data, SortDirection::Desc, pool)
      .await?
      .then_order_by(key::published_at)
      .then_order_by(key::pictrs_alias);

    let conn = &mut get_conn(pool).await?;
    let res = paginated_query
      .load::<Self>(conn)
      .await
      .with_lemmy_type(LemmyErrorType::NotFound)?;

    paginate_response(res, limit, cursor_data)
  }

  pub async fn get_all_by_person_id(
    pool: &mut DbPool<'_>,
    person_id: PersonId,
  ) -> LemmyResult<Vec<Self>> {
    let conn = &mut get_conn(pool).await?;
    Self::joins()
      .filter(local_image::person_id.eq(person_id))
      .select(Self::as_select())
      .load::<Self>(conn)
      .await
      .with_lemmy_type(LemmyErrorType::NotFound)
  }

  pub async fn get_all_paged(
    pool: &mut DbPool<'_>,
    cursor_data: Option<PaginationCursor>,
    limit: Option<i64>,
  ) -> LemmyResult<PagedResponse<Self>> {
    let limit = limit_fetch(limit, None)?;

    let query = Self::joins()
      .select(Self::as_select())
      .limit(limit)
      .into_boxed();

    let paginated_query = Self::paginate(query, &cursor_data, SortDirection::Desc, pool)
      .await?
      .then_order_by(key::published_at)
      .then_order_by(key::pictrs_alias);
    let conn = &mut get_conn(pool).await?;
    let res = paginated_query
      .load::<Self>(conn)
      .await
      .with_lemmy_type(LemmyErrorType::NotFound)?;
    paginate_response(res, limit, cursor_data)
  }
}

impl PaginationCursorConversion for LocalImageView {
  type PaginatedType = LocalImageCursor;
  fn to_cursor(&self) -> CursorData {
    CursorData::new_plain(format!(
      "{},{}",
      self.local_image.published_at.timestamp_micros(),
      self.local_image.pictrs_alias
    ))
  }

  async fn from_cursor(
    cursor: CursorData,
    _pool: &mut DbPool<'_>,
  ) -> LemmyResult<Self::PaginatedType> {
    let data = cursor.plain();
    let (published_at, pictrs_alias) = data
      .split_once(',')
      .ok_or(LemmyErrorType::CouldntParsePaginationToken)?;
    let published_at = DateTime::from_timestamp_micros(published_at.parse()?)
      .ok_or(LemmyErrorType::CouldntParsePaginationToken)?;

    Ok(LocalImageCursor {
      pictrs_alias: pictrs_alias.to_string(),
      published_at,
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use chrono::Days;
  use diesel::insert_into;
  use lemmy_db_schema::source::{
    images::LocalImage,
    instance::Instance,
    person::{Person, PersonInsertForm},
  };
  use lemmy_diesel_utils::{connection::build_db_pool_for_tests, traits::Crud};
  use pretty_assertions::assert_eq;
  use serial_test::serial;

  async fn insert_image(
    pool: &mut DbPool<'_>,
    person_id: PersonId,
    alias: &str,
    published_at: DateTime<Utc>,
  ) -> LemmyResult<()> {
    let conn = &mut get_conn(pool).await?;
    insert_into(local_image::table)
      .values((
        local_image::pictrs_alias.eq(alias),
        local_image::person_id.eq(person_id),
        local_image::published_at.eq(published_at),
      ))
      .execute(conn)
      .await?;
    Ok(())
  }

  fn aliases(page: &PagedResponse<LocalImageView>) -> Vec<&str> {
    page
      .iter()
      .map(|i| i.local_image.pictrs_alias.as_str())
      .collect()
  }

  #[tokio::test]
  #[serial]
  async fn list_newest_first() -> LemmyResult<()> {
    let pool = &build_db_pool_for_tests();
    let pool = &mut pool.into();

    let instance = Instance::read_or_create(pool, "my_domain.tld").await?;
    let person =
      Person::create(pool, &PersonInsertForm::test_form(instance.id, "timmy_liv")).await?;

    // The alias order differs from the date order. Two images have the same date, and are split
    // over both pages.
    let oldest = DateTime::UNIX_EPOCH;
    let middle = oldest + Days::new(1);
    let newest = oldest + Days::new(2);
    insert_image(pool, person.id, "a.png", middle).await?;
    insert_image(pool, person.id, "b.png", newest).await?;
    insert_image(pool, person.id, "c.png", oldest).await?;
    insert_image(pool, person.id, "d.png", middle).await?;

    let limit = Some(2);

    // Images of a single person
    let page_1 = LocalImageView::get_all_paged_by_person_id(pool, person.id, None, limit).await?;
    assert_eq!(vec!["b.png", "d.png"], aliases(&page_1));

    let page_2 =
      LocalImageView::get_all_paged_by_person_id(pool, person.id, page_1.next_page, limit).await?;
    assert_eq!(vec!["a.png", "c.png"], aliases(&page_2));

    let back =
      LocalImageView::get_all_paged_by_person_id(pool, person.id, page_2.prev_page, limit).await?;
    assert_eq!(vec!["b.png", "d.png"], aliases(&back));

    // Images of all persons
    let page_1 = LocalImageView::get_all_paged(pool, None, limit).await?;
    assert_eq!(vec!["b.png", "d.png"], aliases(&page_1));

    let page_2 = LocalImageView::get_all_paged(pool, page_1.next_page, limit).await?;
    assert_eq!(vec!["a.png", "c.png"], aliases(&page_2));

    let back = LocalImageView::get_all_paged(pool, page_2.prev_page, limit).await?;
    assert_eq!(vec!["b.png", "d.png"], aliases(&back));

    // This also deletes the person and images
    Instance::delete(pool, instance.id).await?;

    Ok(())
  }

  #[tokio::test]
  #[serial]
  async fn paginate_after_cursor_image_deleted() -> LemmyResult<()> {
    let pool = &build_db_pool_for_tests();
    let pool = &mut pool.into();

    let instance = Instance::read_or_create(pool, "my_domain.tld").await?;
    let person =
      Person::create(pool, &PersonInsertForm::test_form(instance.id, "timmy_liv")).await?;

    // Use the current time, to check that the cursor keeps the full precision
    let newest = Utc::now();
    for (days, alias) in [(0, "d.png"), (1, "a.png"), (2, "c.png"), (3, "b.png")] {
      insert_image(pool, person.id, alias, newest - Days::new(days)).await?;
    }

    let limit = Some(2);
    let person_page_1 =
      LocalImageView::get_all_paged_by_person_id(pool, person.id, None, limit).await?;
    assert_eq!(vec!["d.png", "a.png"], aliases(&person_page_1));
    let all_page_1 = LocalImageView::get_all_paged(pool, None, limit).await?;
    assert_eq!(vec!["d.png", "a.png"], aliases(&all_page_1));

    // Delete the image which the next page cursors point to
    LocalImage::delete_by_alias(pool, "a.png").await?;

    let person_page_2 =
      LocalImageView::get_all_paged_by_person_id(pool, person.id, person_page_1.next_page, limit)
        .await?;
    assert_eq!(vec!["c.png", "b.png"], aliases(&person_page_2));
    let all_page_2 = LocalImageView::get_all_paged(pool, all_page_1.next_page, limit).await?;
    assert_eq!(vec!["c.png", "b.png"], aliases(&all_page_2));

    // Same for the previous page cursors
    LocalImage::delete_by_alias(pool, "c.png").await?;

    let back =
      LocalImageView::get_all_paged_by_person_id(pool, person.id, person_page_2.prev_page, limit)
        .await?;
    assert_eq!(vec!["d.png"], aliases(&back));
    let back = LocalImageView::get_all_paged(pool, all_page_2.prev_page, limit).await?;
    assert_eq!(vec!["d.png"], aliases(&back));

    Instance::delete(pool, instance.id).await?;

    Ok(())
  }
}
