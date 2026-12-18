use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Point {
    pub pos_linear: Option<f64>,
    pub pos_press_fixed: Option<f64>,
    pub pos_force: Option<f64>,
    pub load: Option<f64>,
    pub bend: Option<f64>, // Historical only; never encoded by the current layout.
    pub bend_min: Option<f64>,
    pub bend_max: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Station {
    pub load: Option<f64>,
    // Historical metadata retained for lossless database round trips.
    pub enabled: Option<i16>,
    pub num_points: Option<i16>,
    pub max_rot: Option<i16>,
    pub settle_time: Option<i16>,
    pub load_tol: Option<f64>,
    pub bend_tol: Option<f64>,
    // Fixed length preserves each PLC index 0..9, including historical JSON keys.
    pub points: [Point; 10],
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stations {
    pub butt: Station,
    pub tip: Station,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct RecipeSummary {
    pub id: i64,
    pub customer: String,
    pub sku: String,
    pub recipe_rev: i32,
    pub updated_at: DateTime<Utc>,
    pub configured: bool,
    pub club_type: Option<i16>,
    pub club_length_mm: Option<i16>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipe {
    #[serde(flatten)]
    pub summary: RecipeSummary,
    pub stations: Stations,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveRecipe {
    pub club_type: Option<i16>,
    pub club_length_mm: Option<i16>,
    pub sku: String,
    pub recipe_rev: i32,
    pub stations: Stations,
}

pub fn validate_sku(sku: &str) -> Result<(), String> {
    if sku.trim().is_empty() || sku.len() > 20 || !sku.is_ascii() || sku.contains('\0') {
        return Err("SKU phải có 1–20 ký tự ASCII, không chứa ký tự NUL.".into());
    }
    Ok(())
}

pub fn validate_customer(customer: &str) -> Result<(), String> {
    if customer.trim().is_empty() || customer.contains('\0') {
        return Err("Khách hàng không hợp lệ.".into());
    }
    Ok(())
}

fn valid_real(value: f64) -> bool {
    value.is_finite() && (value as f32).is_finite()
}

fn validate_station(s: &Station, label: &str, measured: usize) -> Result<(), String> {
    if !s.load.is_some_and(|v| valid_real(v) && (v as f32) > 0.0) {
        return Err(format!("{label}: nhập lực chung lớn hơn 0 (g)."));
    }
    for (i, p) in s.points.iter().enumerate() {
        for (name, value, max) in [("tịnh tiến", p.pos_linear, 1300.0),
            ("đè cố định", p.pos_press_fixed, 80.0), ("đo lực", p.pos_force, 400.0)] {
            if value.is_some_and(|v| !valid_real(v) || v < 0.0 || v > max) {
                return Err(format!("{label}, index {i}: vị trí {name} phải từ 0 đến {max} mm."));
            }
        }
        for value in [p.bend_min, p.bend_max].into_iter().flatten() {
            if !valid_real(value) {
                return Err(format!("{label}, index {i}: ngưỡng cong phải biểu diễn được bằng REAL."));
            }
        }
        // Word illustration: index 0 = Home; TIP measured at 1..4, BUTT at 1.
        // Other configured movement positions are preserved; no index shifting.
        if (1..=measured).contains(&i) && [p.pos_linear, p.pos_press_fixed, p.pos_force, p.bend_min, p.bend_max].iter().any(Option::is_none) {
            return Err(format!("{label}, index {i}: nhập đủ ba vị trí và hai ngưỡng Min/Max."));
        }
    }
    Ok(())
}

impl SaveRecipe {
    pub fn validate(&self) -> Result<(), String> {
        validate_sku(&self.sku)?;
        if self.recipe_rev < 0 { return Err("Phiên bản quy cách không hợp lệ.".into()); }
        if !matches!(self.club_type, Some(1 | 2)) { return Err("Chọn loại gậy dài hoặc gậy ngắn.".into()); }
        if !self.club_length_mm.is_some_and(|v| v > 0) { return Err("Chiều dài gậy phải là số nguyên dương (mm).".into()); }
        validate_station(&self.stations.butt, "TIP", 4)?;
        validate_station(&self.stations.tip, "BUTT", 1)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn customers_are_names_not_plc_identifiers_and_skus_keep_the_mapping_limit() {
        assert!(validate_customer("Khách hàng mới").is_ok());
        assert!(validate_customer(" ").is_err());
        assert!(validate_customer("customer\0").is_err());
        assert!(validate_sku(&"A".repeat(20)).is_ok());
        for sku in [" ".to_string(), "A".repeat(21), "Mã-hàng".into(), "SKU\0".into()] {
            assert!(validate_sku(&sku).is_err());
        }
    }

    pub fn valid_recipe() -> SaveRecipe {
        let mut butt = Station {
            load: Some(2700.0),
            enabled: Some(1),
            num_points: Some(4),
            max_rot: Some(0),
            settle_time: Some(0),
            load_tol: Some(0.0),
            bend_tol: Some(0.0),
            ..Station::default()
        };
        butt.points[0] = Point { bend_min: Some(1.0), bend_max: Some(2.0),
            pos_linear: Some(0.0),
            pos_press_fixed: Some(0.0),
            pos_force: Some(0.0),
            load: Some(100.0),
            bend: Some(1.0),
        };
        for i in 1..4 {
            butt.points[i] = butt.points[0].clone();
        }
        let mut tip = butt.clone();
        tip.num_points = Some(1);
        tip.points[1..].fill(Point::default());
        for i in 1..=4 { butt.points[i] = butt.points[0].clone(); }
        tip.points[1] = tip.points[0].clone();
        SaveRecipe { club_type: Some(1), club_length_mm: Some(1000),
            sku: "MH1253R".into(),
            recipe_rev: 0,
            stations: Stations { butt, tip },
        }
    }

}
