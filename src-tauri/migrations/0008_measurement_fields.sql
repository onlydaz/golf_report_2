-- Provenance only: old reserve words must not become error code 0.
-- No historical measurements are updated or backfilled.
ALTER TABLE stick ADD COLUMN has_ng_type BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE point_result ADD COLUMN ng_type SMALLINT;
ALTER TABLE point_result ADD COLUMN linear_position_mm REAL;
ALTER TABLE station_result ADD COLUMN distance_raw REAL; -- Workbook unit/meaning still pending; retain separately.
