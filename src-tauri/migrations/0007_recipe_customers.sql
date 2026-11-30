-- Customer names are catalog data; each new customer is created with its first SKU.
ALTER TABLE recipes DROP CONSTRAINT recipes_customer_check;
ALTER TABLE recipes ADD CONSTRAINT recipes_customer_check CHECK (btrim(customer) <> '');
