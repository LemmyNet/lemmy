-- Since local thumbnails could be generated from posts of external users,
-- use the person_id instead of local_user_id for the LocalImage table.
--
-- Also connect the thumbnail to a post id.
--
-- See https://github.com/LemmyNet/lemmy/issues/5564
ALTER TABLE local_image
    ADD COLUMN person_id int REFERENCES person (id) ON UPDATE CASCADE ON DELETE CASCADE DEFERRABLE,
    ADD COLUMN thumbnail_for_post_id int REFERENCES post (id) ON UPDATE CASCADE ON DELETE CASCADE DEFERRABLE;

-- Update historical person_id columns
-- Note: The local_user_id rows are null for thumbnails, so there's nothing you can do there.
UPDATE
    local_image AS li
SET
    person_id = lu.person_id
FROM
    local_user AS lu
WHERE
    li.local_user_id = lu.id;

-- Remove the local_user_id column
ALTER TABLE local_image
    DROP COLUMN local_user_id;

-- For listing the images of a person, and of all persons, by newest first
CREATE INDEX idx_local_image_person_published ON local_image (person_id, published DESC);

CREATE INDEX idx_local_image_published ON local_image (published DESC);

ALTER TABLE local_image
    ALTER CONSTRAINT local_image_person_id_fkey NOT DEFERRABLE,
    ALTER CONSTRAINT local_image_thumbnail_for_post_id_fkey NOT DEFERRABLE;

ANALYZE local_image;

