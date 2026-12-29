-- the retention of `Visit`: after setting 0, store main
WITH "jadpo_due" AS (
  SELECT "id"
  FROM "visit"
  WHERE "at" < $1
  ORDER BY "at" ASC, "id" ASC
  LIMIT 500
  FOR UPDATE SKIP LOCKED
)
DELETE FROM "visit"
WHERE "id" IN (SELECT "id" FROM "jadpo_due")
RETURNING "id"
-- $1: Cutoff as Timestamp
