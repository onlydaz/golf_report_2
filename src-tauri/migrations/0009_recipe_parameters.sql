-- Retain all legacy columns and JSON keys. New fields start NULL, not inferred.
ALTER TABLE recipes ADD COLUMN club_type SMALLINT CHECK (club_type IN (1, 2));
ALTER TABLE recipes ADD COLUMN club_length_mm SMALLINT CHECK (club_length_mm > 0);
ALTER TABLE recipe_stations ADD COLUMN load_g DOUBLE PRECISION
    CHECK (load_g > 0 AND load_g < 'Infinity'::float8);

CREATE TABLE customers (
    name TEXT PRIMARY KEY CHECK (btrim(name) <> '')
);
-- Preserve installed catalog names exactly, including any historical whitespace.
INSERT INTO customers (name) SELECT DISTINCT customer FROM recipes;
ALTER TABLE recipes ADD CONSTRAINT recipes_customer_fk FOREIGN KEY (customer)
    REFERENCES customers(name) ON DELETE RESTRICT ON UPDATE RESTRICT;
