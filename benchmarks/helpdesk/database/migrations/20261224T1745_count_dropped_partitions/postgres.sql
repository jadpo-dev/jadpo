-- 20261224T1745_count_dropped_partitions: written by `jadpo migrate new` from the snapshots; never edit it by hand.

-- store: main
ALTER TABLE "jadpo_schedule_runs" ADD COLUMN "partitions" integer;
ALTER TABLE "customer" ADD CONSTRAINT "customer_name_rules" CHECK (char_length("name") >= 1 AND char_length("name") <= 120) NOT VALID;
ALTER TABLE "customer" ADD CONSTRAINT "customer_phone_rules" CHECK (char_length("phone") >= 5 AND char_length("phone") <= 32) NOT VALID;
ALTER TABLE "macro" ADD CONSTRAINT "macro_body_rules" CHECK (char_length("body") >= 1 AND char_length("body") <= 5000) NOT VALID;
ALTER TABLE "macro" ADD CONSTRAINT "macro_title_rules" CHECK (char_length("title") >= 1 AND char_length("title") <= 80) NOT VALID;
ALTER TABLE "membership" ADD CONSTRAINT "membership_display_name_rules" CHECK (char_length("display_name") >= 1 AND char_length("display_name") <= 120) NOT VALID;
ALTER TABLE "membership" ADD CONSTRAINT "membership_role_rules" CHECK ("role" IN ('admin', 'agent', 'owner', 'viewer')) NOT VALID;
ALTER TABLE "note" ADD CONSTRAINT "note_body_rules" CHECK (char_length("body") >= 1 AND char_length("body") <= 5000) NOT VALID;
ALTER TABLE "reply" ADD CONSTRAINT "reply_body_rules" CHECK (char_length("body") >= 1 AND char_length("body") <= 5000) NOT VALID;
ALTER TABLE "tag" ADD CONSTRAINT "tag_name_rules" CHECK (char_length("name") >= 1 AND char_length("name") <= 40) NOT VALID;
ALTER TABLE "ticket" ADD CONSTRAINT "ticket_priority_rules" CHECK ("priority" IN ('high', 'low', 'normal', 'urgent')) NOT VALID;
ALTER TABLE "ticket" ADD CONSTRAINT "ticket_status_rules" CHECK ("status" IN ('open', 'pending', 'solved')) NOT VALID;
ALTER TABLE "ticket" ADD CONSTRAINT "ticket_subject_rules" CHECK (char_length("subject") >= 1 AND char_length("subject") <= 200) NOT VALID;
ALTER TABLE "user" ADD CONSTRAINT "user_status_rules" CHECK ("status" IN ('active', 'disabled')) NOT VALID;
ALTER TABLE "workspace" ADD CONSTRAINT "workspace_name_rules" CHECK (char_length("name") >= 1 AND char_length("name") <= 80) NOT VALID;
-- step: check every stored value keeps its field's rules, locking out neither reads nor writes
-- breaks Customer.name: `min_length: 1`, `max_length: 120`
SELECT count(*) FROM "customer" WHERE NOT (char_length("name") >= 1 AND char_length("name") <= 120);
ALTER TABLE "customer" VALIDATE CONSTRAINT "customer_name_rules";
-- breaks Customer.phone: `min_length: 5`, `max_length: 32`
SELECT count(*) FROM "customer" WHERE NOT (char_length("phone") >= 5 AND char_length("phone") <= 32);
ALTER TABLE "customer" VALIDATE CONSTRAINT "customer_phone_rules";
-- breaks Macro.body: `min_length: 1`, `max_length: 5000`
SELECT count(*) FROM "macro" WHERE NOT (char_length("body") >= 1 AND char_length("body") <= 5000);
ALTER TABLE "macro" VALIDATE CONSTRAINT "macro_body_rules";
-- breaks Macro.title: `min_length: 1`, `max_length: 80`
SELECT count(*) FROM "macro" WHERE NOT (char_length("title") >= 1 AND char_length("title") <= 80);
ALTER TABLE "macro" VALIDATE CONSTRAINT "macro_title_rules";
-- breaks Membership.display_name: `min_length: 1`, `max_length: 120`
SELECT count(*) FROM "membership" WHERE NOT (char_length("display_name") >= 1 AND char_length("display_name") <= 120);
ALTER TABLE "membership" VALIDATE CONSTRAINT "membership_display_name_rules";
-- breaks Membership.role: `admin` or `agent` or `owner` or `viewer`
SELECT count(*) FROM "membership" WHERE NOT ("role" IN ('admin', 'agent', 'owner', 'viewer'));
ALTER TABLE "membership" VALIDATE CONSTRAINT "membership_role_rules";
-- breaks Note.body: `min_length: 1`, `max_length: 5000`
SELECT count(*) FROM "note" WHERE NOT (char_length("body") >= 1 AND char_length("body") <= 5000);
ALTER TABLE "note" VALIDATE CONSTRAINT "note_body_rules";
-- breaks Reply.body: `min_length: 1`, `max_length: 5000`
SELECT count(*) FROM "reply" WHERE NOT (char_length("body") >= 1 AND char_length("body") <= 5000);
ALTER TABLE "reply" VALIDATE CONSTRAINT "reply_body_rules";
-- breaks Tag.name: `min_length: 1`, `max_length: 40`
SELECT count(*) FROM "tag" WHERE NOT (char_length("name") >= 1 AND char_length("name") <= 40);
ALTER TABLE "tag" VALIDATE CONSTRAINT "tag_name_rules";
-- breaks Ticket.priority: `high` or `low` or `normal` or `urgent`
SELECT count(*) FROM "ticket" WHERE NOT ("priority" IN ('high', 'low', 'normal', 'urgent'));
ALTER TABLE "ticket" VALIDATE CONSTRAINT "ticket_priority_rules";
-- breaks Ticket.status: `open` or `pending` or `solved`
SELECT count(*) FROM "ticket" WHERE NOT ("status" IN ('open', 'pending', 'solved'));
ALTER TABLE "ticket" VALIDATE CONSTRAINT "ticket_status_rules";
-- breaks Ticket.subject: `min_length: 1`, `max_length: 200`
SELECT count(*) FROM "ticket" WHERE NOT (char_length("subject") >= 1 AND char_length("subject") <= 200);
ALTER TABLE "ticket" VALIDATE CONSTRAINT "ticket_subject_rules";
-- breaks User.status: `active` or `disabled`
SELECT count(*) FROM "user" WHERE NOT ("status" IN ('active', 'disabled'));
ALTER TABLE "user" VALIDATE CONSTRAINT "user_status_rules";
-- breaks Workspace.name: `min_length: 1`, `max_length: 80`
SELECT count(*) FROM "workspace" WHERE NOT (char_length("name") >= 1 AND char_length("name") <= 80);
ALTER TABLE "workspace" VALIDATE CONSTRAINT "workspace_name_rules";
