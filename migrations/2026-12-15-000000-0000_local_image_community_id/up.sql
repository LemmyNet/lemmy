ALTER TABLE local_image
    ADD COLUMN community_id int REFERENCES community (id) ON UPDATE CASCADE ON DELETE CASCADE;

CREATE INDEX idx_local_image_community_id ON local_image (community_id)
WHERE
    community_id IS NOT NULL;

