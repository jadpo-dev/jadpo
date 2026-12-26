-- 20261224T1745_count_dropped_partitions: written by `jadpo migrate new` from the snapshots; never edit it by hand.

-- store: main
ALTER TABLE "jadpo_schedule_runs" ADD COLUMN "partitions" integer;
ALTER TABLE "service" ADD CONSTRAINT "service_status_rules" CHECK ("status" IN ('active', 'disabled')) NOT VALID;
ALTER TABLE "todo" ADD CONSTRAINT "todo_status_rules" CHECK ("status" IN ('done', 'open')) NOT VALID;
ALTER TABLE "todo" ADD CONSTRAINT "todo_title_rules" CHECK (char_length("title") >= 1 AND char_length("title") <= 200) NOT VALID;
ALTER TABLE "user" ADD CONSTRAINT "user_status_rules" CHECK ("status" IN ('active', 'disabled')) NOT VALID;
-- step: check every stored value keeps its field's rules, locking out neither reads nor writes
-- breaks Service.status: `active` or `disabled`
SELECT count(*) FROM "service" WHERE NOT ("status" IN ('active', 'disabled'));
ALTER TABLE "service" VALIDATE CONSTRAINT "service_status_rules";
-- breaks Todo.status: `done` or `open`
SELECT count(*) FROM "todo" WHERE NOT ("status" IN ('done', 'open'));
ALTER TABLE "todo" VALIDATE CONSTRAINT "todo_status_rules";
-- breaks Todo.title: `min_length: 1`, `max_length: 200`
SELECT count(*) FROM "todo" WHERE NOT (char_length("title") >= 1 AND char_length("title") <= 200);
ALTER TABLE "todo" VALIDATE CONSTRAINT "todo_title_rules";
-- breaks User.status: `active` or `disabled`
SELECT count(*) FROM "user" WHERE NOT ("status" IN ('active', 'disabled'));
ALTER TABLE "user" VALIDATE CONSTRAINT "user_status_rules";
