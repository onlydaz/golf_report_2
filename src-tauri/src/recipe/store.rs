use sqlx::{PgConnection, PgPool};

use super::model::{Recipe, RecipeSummary, SaveRecipe, Station, Stations, validate_customer, validate_sku};

fn db_error(e: impl std::fmt::Display) -> String {
    format!("Lỗi cơ sở dữ liệu công thức: {e}")
}

#[derive(sqlx::FromRow)]
struct StationRow {
    station: String,
    load_g: Option<f64>,
    enabled: Option<i16>,
    num_points: Option<i16>,
    max_rot: Option<i16>,
    settle_time: Option<i16>,
    load_tol: Option<f64>,
    bend_tol: Option<f64>,
    points: String,
}

pub async fn list(pool: &PgPool) -> Result<Vec<RecipeSummary>, String> {
    sqlx::query_as::<_, RecipeSummary>(
        "SELECT id, customer, sku, recipe_rev, updated_at, recipe_rev > 0 AS configured, club_type, club_length_mm
         FROM recipes ORDER BY customer DESC, sku",
    )
    .fetch_all(pool)
    .await
    .map_err(db_error)
}

pub async fn create(pool: &PgPool, customer: &str, sku: &str) -> Result<RecipeSummary, String> {
    let customer = customer.trim();
    let sku = sku.trim();
    validate_customer(customer)?;
    validate_sku(sku)?;
    let mut tx = pool.begin().await.map_err(db_error)?;
    // Parent row lock serializes against customer deletion; FK protects other processes.
    let exists: Option<String> = sqlx::query_scalar("SELECT name FROM customers WHERE name = $1 FOR KEY SHARE")
        .bind(customer).fetch_optional(&mut *tx).await.map_err(db_error)?;
    if exists.is_none() { return Err("Khách hàng chưa tồn tại. Hãy thêm khách hàng trước.".into()); }
    let summary = sqlx::query_as::<_, RecipeSummary>(
        "INSERT INTO recipes (customer, sku) VALUES ($1, $2)
         RETURNING id, customer, sku, recipe_rev, updated_at, recipe_rev > 0 AS configured, club_type, club_length_mm",
    )
    .bind(customer)
    .bind(sku)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| {
        if error.as_database_error().is_some_and(|e| e.is_unique_violation()) {
            "Mã hàng đã tồn tại. Vui lòng nhập SKU khác.".to_string()
        } else {
            db_error(error)
        }
    })?;
    let points = serde_json::to_string(&Station::default().points).map_err(db_error)?;
    sqlx::query(
        "INSERT INTO recipe_stations (recipe_id, station, points, load_g)
         SELECT $1, station, $2::jsonb, 2700 FROM (VALUES ('BUTT'), ('TIP')) AS s(station)",
    )
    .bind(summary.id)
    .bind(points)
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(summary)
}

pub async fn delete(pool: &PgPool, sku: &str) -> Result<(), String> {
    validate_sku(sku)?;
    let mut tx = pool.begin().await.map_err(db_error)?;
    let recipe: Option<(i64, i32)> = sqlx::query_as(
        "SELECT id, recipe_rev FROM recipes WHERE sku = $1 FOR UPDATE",
    )
    .bind(sku)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?;
    let (id, recipe_rev) = recipe.ok_or("Không tìm thấy mã hàng trong danh sách công thức.")?;
    if recipe_rev > 0 {
        return Err("Không thể xóa SKU đã lưu quy cách đo.".into());
    }
    let has_measurements: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM stick WHERE product_code = $1)",
    )
    .bind(sku)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_error)?;
    if has_measurements {
        return Err("Không thể xóa SKU đã có dữ liệu đo.".into());
    }
    // Remove only the unconfigured SKU's empty station rows, without cascading
    // into measurement or other production records.
    sqlx::query("DELETE FROM recipe_stations WHERE recipe_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    sqlx::query("DELETE FROM recipes WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)
}

// The parent lock keeps metadata and both stations at the same revision.
async fn load(conn: &mut PgConnection, sku: &str, for_save: bool) -> Result<Recipe, String> {
    let sql = if for_save {
        "SELECT id, customer, sku, recipe_rev, updated_at, recipe_rev > 0 AS configured, club_type, club_length_mm
         FROM recipes WHERE sku = $1 FOR UPDATE"
    } else {
        "SELECT id, customer, sku, recipe_rev, updated_at, recipe_rev > 0 AS configured, club_type, club_length_mm
         FROM recipes WHERE sku = $1 FOR SHARE"
    };
    let summary = sqlx::query_as::<_, RecipeSummary>(sql)
        .bind(sku)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_error)?
        .ok_or("Không tìm thấy mã hàng trong danh sách công thức.")?;
    let rows = sqlx::query_as::<_, StationRow>(
        "SELECT station, load_g, enabled, num_points, max_rot, settle_time, load_tol, bend_tol,
                points::text AS points FROM recipe_stations WHERE recipe_id = $1 ORDER BY station",
    )
    .bind(summary.id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_error)?;
    if rows.len() != 2 {
        return Err("Công thức thiếu trạm BUTT hoặc TIP.".into());
    }
    let mut stations = Stations::default();
    for row in rows {
        let station = Station {
            load: row.load_g,
            enabled: row.enabled,
            num_points: row.num_points,
            max_rot: row.max_rot,
            settle_time: row.settle_time,
            load_tol: row.load_tol,
            bend_tol: row.bend_tol,
            points: serde_json::from_str(&row.points).map_err(db_error)?,
        };
        match row.station.as_str() {
            "BUTT" => stations.butt = station,
            "TIP" => stations.tip = station,
            _ => return Err("Tên trạm công thức không hợp lệ.".into()),
        }
    }
    Ok(Recipe { summary, stations })
}

pub async fn get(pool: &PgPool, sku: &str) -> Result<Recipe, String> {
    validate_sku(sku)?;
    let mut tx = pool.begin().await.map_err(db_error)?;
    let recipe = load(&mut tx, sku, false).await?;
    tx.commit().await.map_err(db_error)?;
    Ok(recipe)
}

pub async fn save(pool: &PgPool, input: SaveRecipe) -> Result<Recipe, String> {
    input.validate()?;
    let mut tx = pool.begin().await.map_err(db_error)?;
    let mut current = load(&mut tx, &input.sku, true).await?;
    if current.summary.recipe_rev != input.recipe_rev {
        return Err("Công thức đã được thay đổi ở phiên khác. Hãy tải lại trước khi lưu.".into());
    }
    if current.stations != input.stations || current.summary.club_type != input.club_type
        || current.summary.club_length_mm != input.club_length_mm {
        if current.summary.recipe_rev == i32::MAX {
            return Err("Phiên bản công thức đã đạt giới hạn DINT.".into());
        }
        for (name, station) in [("BUTT", &input.stations.butt), ("TIP", &input.stations.tip)] {
            let points = serde_json::to_string(&station.points).map_err(db_error)?;
            sqlx::query(
                "UPDATE recipe_stations SET enabled = $3, num_points = $4, max_rot = $5,
                 settle_time = $6, load_tol = $7, bend_tol = $8, points = $9::jsonb, load_g = $10
                 WHERE recipe_id = $1 AND station = $2",
            )
            .bind(current.summary.id)
            .bind(name)
            .bind(station.enabled)
            .bind(station.num_points)
            .bind(station.max_rot)
            .bind(station.settle_time)
            .bind(station.load_tol)
            .bind(station.bend_tol)
            .bind(points)
            .bind(station.load)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        }
        current.summary = sqlx::query_as::<_, RecipeSummary>(
            "UPDATE recipes SET recipe_rev = recipe_rev + 1, updated_at = clock_timestamp(), club_type = $2, club_length_mm = $3
             WHERE id = $1 RETURNING id, customer, sku, recipe_rev, updated_at, recipe_rev > 0 AS configured, club_type, club_length_mm"
        ).bind(current.summary.id).bind(input.club_type).bind(input.club_length_mm).fetch_one(&mut *tx).await.map_err(db_error)?;
        current.stations = input.stations;
    }
    tx.commit().await.map_err(db_error)?;
    Ok(current)
}

pub async fn customers(pool: &PgPool) -> Result<Vec<String>, String> {
    sqlx::query_scalar("SELECT name FROM customers ORDER BY name").fetch_all(pool).await.map_err(db_error)
}

pub async fn create_customer(pool: &PgPool, name: &str) -> Result<(), String> {
    let name = name.trim();
    validate_customer(name)?;
    sqlx::query("INSERT INTO customers (name) VALUES ($1)").bind(name).execute(pool).await
        .map_err(|e| if e.as_database_error().is_some_and(|e| e.is_unique_violation()) {
            "Khách hàng đã tồn tại.".to_string()
        } else { db_error(e) })?;
    Ok(())
}

pub async fn delete_customer(pool: &PgPool, name: &str) -> Result<(), String> {
    validate_customer(name)?;
    let mut tx = pool.begin().await.map_err(db_error)?;
    let found: Option<String> = sqlx::query_scalar("SELECT name FROM customers WHERE name = $1 FOR UPDATE")
        .bind(name).fetch_optional(&mut *tx).await.map_err(db_error)?;
    if found.is_none() { return Err("Không tìm thấy khách hàng.".into()); }
    let used: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recipes WHERE customer = $1)")
        .bind(name).fetch_one(&mut *tx).await.map_err(db_error)?;
    if used { return Err("Không thể xóa khách hàng đang có SKU/Quy cách đo hoặc dữ liệu liên quan.".into()); }
    sqlx::query("DELETE FROM customers WHERE name = $1").bind(name).execute(&mut *tx).await.map_err(db_error)?;
    tx.commit().await.map_err(db_error)
}
