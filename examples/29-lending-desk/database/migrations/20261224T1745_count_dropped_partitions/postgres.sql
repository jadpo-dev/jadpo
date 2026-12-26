-- 20261224T1745_count_dropped_partitions: written by `jadpo migrate new` from the snapshots; never edit it by hand.

-- store: main
ALTER TABLE "jadpo_schedule_runs" ADD COLUMN "partitions" integer;
ALTER TABLE "book" ADD CONSTRAINT "book_author_rules" CHECK (char_length("author") >= 1 AND char_length("author") <= 120) NOT VALID;
ALTER TABLE "book" ADD CONSTRAINT "book_donor_rules" CHECK (char_length("donor") >= 1 AND char_length("donor") <= 80) NOT VALID;
ALTER TABLE "book" ADD CONSTRAINT "book_shelf_rules" CHECK (char_length("shelf") >= 1 AND char_length("shelf") <= 20) NOT VALID;
ALTER TABLE "book" ADD CONSTRAINT "book_title_rules" CHECK (char_length("title") >= 1 AND char_length("title") <= 200) NOT VALID;
ALTER TABLE "patron" ADD CONSTRAINT "patron_name_rules" CHECK (char_length("name") >= 1 AND char_length("name") <= 80) NOT VALID;
ALTER TABLE "staff_member" ADD CONSTRAINT "staff_member_role_rules" CHECK ("role" IN ('admin', 'front_desk')) NOT VALID;
-- step: check every stored value keeps its field's rules, locking out neither reads nor writes
-- breaks Book.author: `min_length: 1`, `max_length: 120`
SELECT count(*) FROM "book" WHERE NOT (char_length("author") >= 1 AND char_length("author") <= 120);
ALTER TABLE "book" VALIDATE CONSTRAINT "book_author_rules";
-- breaks Book.donor: `min_length: 1`, `max_length: 80`
SELECT count(*) FROM "book" WHERE NOT (char_length("donor") >= 1 AND char_length("donor") <= 80);
ALTER TABLE "book" VALIDATE CONSTRAINT "book_donor_rules";
-- breaks Book.shelf: `min_length: 1`, `max_length: 20`
SELECT count(*) FROM "book" WHERE NOT (char_length("shelf") >= 1 AND char_length("shelf") <= 20);
ALTER TABLE "book" VALIDATE CONSTRAINT "book_shelf_rules";
-- breaks Book.title: `min_length: 1`, `max_length: 200`
SELECT count(*) FROM "book" WHERE NOT (char_length("title") >= 1 AND char_length("title") <= 200);
ALTER TABLE "book" VALIDATE CONSTRAINT "book_title_rules";
-- breaks Patron.name: `min_length: 1`, `max_length: 80`
SELECT count(*) FROM "patron" WHERE NOT (char_length("name") >= 1 AND char_length("name") <= 80);
ALTER TABLE "patron" VALIDATE CONSTRAINT "patron_name_rules";
-- breaks StaffMember.role: `admin` or `front_desk`
SELECT count(*) FROM "staff_member" WHERE NOT ("role" IN ('admin', 'front_desk'));
ALTER TABLE "staff_member" VALIDATE CONSTRAINT "staff_member_role_rules";
