-- 20261224T1745_count_dropped_partitions: written by `jadpo migrate new` from the snapshots; never edit it by hand.

-- store: main
ALTER TABLE "jadpo_schedule_runs" ADD COLUMN "partitions" integer;
ALTER TABLE "book" ADD CONSTRAINT "book_in_house_uses_rules" CHECK ("in_house_uses" >= 0) NOT VALID;
ALTER TABLE "book" ADD CONSTRAINT "book_times_lent_rules" CHECK ("times_lent" >= 0) NOT VALID;
ALTER TABLE "book" ADD CONSTRAINT "book_title_rules" CHECK (char_length("title") >= 1 AND char_length("title") <= 200) NOT VALID;
ALTER TABLE "book" ADD CONSTRAINT "book_wear_rules" CHECK ("wear" IN ('fragile', 'pristine', 'worn')) NOT VALID;
ALTER TABLE "loan" ADD CONSTRAINT "loan_status_rules" CHECK ("status" IN ('lost', 'out', 'returned')) NOT VALID;
ALTER TABLE "member" ADD CONSTRAINT "member_name_rules" CHECK (char_length("name") >= 1 AND char_length("name") <= 80) NOT VALID;
-- step: check every stored value keeps its field's rules, locking out neither reads nor writes
-- breaks Book.in_house_uses: `min: 0`
SELECT count(*) FROM "book" WHERE NOT ("in_house_uses" >= 0);
ALTER TABLE "book" VALIDATE CONSTRAINT "book_in_house_uses_rules";
-- breaks Book.times_lent: `min: 0`
SELECT count(*) FROM "book" WHERE NOT ("times_lent" >= 0);
ALTER TABLE "book" VALIDATE CONSTRAINT "book_times_lent_rules";
-- breaks Book.title: `min_length: 1`, `max_length: 200`
SELECT count(*) FROM "book" WHERE NOT (char_length("title") >= 1 AND char_length("title") <= 200);
ALTER TABLE "book" VALIDATE CONSTRAINT "book_title_rules";
-- breaks Book.wear: `fragile` or `pristine` or `worn`
SELECT count(*) FROM "book" WHERE NOT ("wear" IN ('fragile', 'pristine', 'worn'));
ALTER TABLE "book" VALIDATE CONSTRAINT "book_wear_rules";
-- breaks Loan.status: `lost` or `out` or `returned`
SELECT count(*) FROM "loan" WHERE NOT ("status" IN ('lost', 'out', 'returned'));
ALTER TABLE "loan" VALIDATE CONSTRAINT "loan_status_rules";
-- breaks Member.name: `min_length: 1`, `max_length: 80`
SELECT count(*) FROM "member" WHERE NOT (char_length("name") >= 1 AND char_length("name") <= 80);
ALTER TABLE "member" VALIDATE CONSTRAINT "member_name_rules";
