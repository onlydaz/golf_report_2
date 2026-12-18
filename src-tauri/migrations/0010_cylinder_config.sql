-- One machine configuration. No seed values or operational limits are invented.
CREATE TABLE cylinder_config (
    id SMALLINT PRIMARY KEY CHECK (id = 1),
    speed SMALLINT[] NOT NULL CHECK (array_ndims(speed) = 1 AND cardinality(speed) = 5 AND array_lower(speed, 1) = 1 AND array_position(speed, NULL) IS NULL),
    acc SMALLINT[] NOT NULL CHECK (array_ndims(acc) = 1 AND cardinality(acc) = 5 AND array_lower(acc, 1) = 1 AND array_position(acc, NULL) IS NULL),
    dec SMALLINT[] NOT NULL CHECK (array_ndims(dec) = 1 AND cardinality(dec) = 5 AND array_lower(dec, 1) = 1 AND array_position(dec, NULL) IS NULL),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
