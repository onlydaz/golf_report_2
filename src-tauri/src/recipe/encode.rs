//! Current X212PI_Recipe_RegisterMap_V1.0.xlsx, worksheet Recipe D20020.
//! WORD addresses stay fixed; the old Load arrays now contain BendMin.
use super::model::{Recipe, SaveRecipe, Station};

pub const RECIPE_BASE: u16 = 20020 + crate::plc::registers::MODBUS_OFFSET;
pub const WORD_COUNT: usize = 272;

pub fn encode(recipe: &Recipe) -> Result<[u16; WORD_COUNT], String> {
    if !recipe.summary.configured || recipe.summary.recipe_rev <= 0 {
        return Err("Quy cách chưa được thiết lập và lưu hợp lệ.".into());
    }
    SaveRecipe {
        sku: recipe.summary.sku.clone(), recipe_rev: recipe.summary.recipe_rev,
        club_type: recipe.summary.club_type, club_length_mm: recipe.summary.club_length_mm,
        stations: recipe.stations.clone(),
    }.validate()?;
    let mut words = [0; WORD_COUNT];
    words[0] = 3;
    words[1] = WORD_COUNT as u16;
    for (i, byte) in recipe.summary.sku.bytes().enumerate() {
        words[2 + i / 2] |= (byte as u16) << (8 * (i % 2));
    }
    put_u32(&mut words, 12, recipe.summary.recipe_rev as u32);
    words[16] = recipe.summary.club_type.unwrap() as u16; // D20036
    words[17] = recipe.summary.club_length_mm.unwrap() as u16; // D20037
    put_real(&mut words, 18, recipe.stations.butt.load.unwrap()); // TIP, D20038
    put_real(&mut words, 136, recipe.stations.tip.load.unwrap()); // BUTT, D20156
    put_station(&mut words, 16, &recipe.stations.butt);
    put_station(&mut words, 136, &recipe.stations.tip);
    Ok(words)
}

fn put_u32(words: &mut [u16], offset: usize, bits: u32) {
    words[offset] = bits as u16;
    words[offset + 1] = (bits >> 16) as u16;
}
fn put_real(words: &mut [u16], offset: usize, value: f64) {
    put_u32(words, offset, (value as f32).to_bits());
}
fn put_station(words: &mut [u16], base: usize, station: &Station) {
    for (i, p) in station.points.iter().enumerate() {
        for (offset, value) in [(12, p.pos_linear), (32, p.pos_press_fixed),
            (52, p.pos_force), (72, p.bend_min), (92, p.bend_max)] {
            if let Some(value) = value { put_real(words, base + offset + 2 * i, value); }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::recipe::model::{RecipeSummary, tests::valid_recipe};

    pub fn saved_recipe() -> Recipe {
        let input = valid_recipe();
        Recipe {
            summary: RecipeSummary { club_type: input.club_type, club_length_mm: input.club_length_mm,
                id: 1,
                customer: "TM".into(),
                sku: input.sku,
                recipe_rev: 0x12345678,
                updated_at: chrono::Utc::now(),
                configured: true,
            },
            stations: input.stations,
        }
    }

}
