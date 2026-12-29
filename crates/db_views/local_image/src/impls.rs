use crate::LocalImageView;
use diesel::{ExpressionMethods, QueryDsl, SelectableHelper};
use diesel_async::RunQueryDsl;
use i_love_jesus::SortDirection;
use lemmy_db_schema::{
  source::images::{LocalImage, local_image_keys as key},
  utils::limit_fetch,
};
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
  type PaginatedType = LocalImage;
  fn to_cursor(&self) -> CursorData {
    // Use pictrs alias
    CursorData::new_plain(self.local_image.pictrs_alias.clone())
  }

  async fn from_cursor(
    cursor: CursorData,
    pool: &mut DbPool<'_>,
  ) -> LemmyResult<Self::PaginatedType> {
    let conn = &mut get_conn(pool).await?;

    // This isn't an id, but a string
    let alias = cursor.plain();

    let token = local_image::table
      .select(Self::PaginatedType::as_select())
      .filter(local_image::pictrs_alias.eq(alias))
      .first(conn)
      .await?;

    Ok(token)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use chrono::{DateTime, Days, Utc};
  use diesel::insert_into;
  use lemmy_db_schema::source::{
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
}
