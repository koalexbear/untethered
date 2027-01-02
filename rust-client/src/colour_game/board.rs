//! The board: 30 hues across, 16 shades from pale to dark. Every client works
//! the colours out the same way, so only a cell's number is ever sent.
use std::sync::LazyLock;

pub const COLUMNS: u16 = 30;
pub const ROWS: u16 = 16;
pub const CELLS: u16 = COLUMNS * ROWS;

/// Row by row from the top left.
pub type Cell = u16;

/// The cell's name on the board: its row's letter and column's number.
pub fn name(cell: Cell) -> String {
    let row = char::from(b'A' + (cell / COLUMNS) as u8);
    format!("{row}{}", cell % COLUMNS + 1)
}

/// Steps between two cells, diagonals counting as one. Hues go round in a
/// circle, so the board's left and right edges meet.
pub fn distance(a: Cell, b: Cell) -> u16 {
    let across = (a % COLUMNS).abs_diff(b % COLUMNS);
    let down = (a / COLUMNS).abs_diff(b / COLUMNS);
    across.min(COLUMNS - across).max(down)
}

/// The cell's sRGB colour.
pub fn colour(cell: Cell) -> [u8; 3] {
    static BOARD: LazyLock<Vec<[u8; 3]>> = LazyLock::new(|| (0..CELLS).map(mix).collect());
    BOARD[usize::from(cell)]
}

/// OKLCH, whose steps look about equally large to people, as vivid as a
/// screen can show each hue at that lightness.
fn mix(cell: Cell) -> [u8; 3] {
    let down = f64::from(cell / COLUMNS) / f64::from(ROWS - 1);
    let lightness = 0.91 - 0.56 * down;
    let hue = (f64::from(cell % COLUMNS) * 360. / f64::from(COLUMNS)).to_radians();
    let (mut low, mut high) = (0., 0.4);
    for _ in 0..24 {
        let middle = (low + high) / 2.;
        let inside = linear(lightness, middle, hue)
            .iter()
            .all(|v| (0. ..=1.).contains(v));
        *(if inside { &mut low } else { &mut high }) = middle;
    }
    linear(lightness, low, hue).map(|v| {
        let v = if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        };
        (v * 255.).round() as u8
    })
}

/// OKLCH to linear sRGB (Björn Ottosson's matrices).
fn linear(lightness: f64, chroma: f64, hue: f64) -> [f64; 3] {
    let (a, b) = (chroma * hue.cos(), chroma * hue.sin());
    let l = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s = (lightness - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_differ_and_the_edges_meet() {
        assert_eq!(name(0), "A1");
        assert_eq!(name(CELLS - 1), "P30");
        assert_eq!(distance(0, 31), 1);
        assert_eq!(distance(0, 29), 1);
        assert_eq!(distance(5, 5 + 3 * COLUMNS), 3);
        for cell in 0..CELLS {
            let right = cell - cell % COLUMNS + (cell + 1) % COLUMNS;
            for next in [right, cell + COLUMNS] {
                if next < CELLS {
                    assert_ne!(colour(cell), colour(next), "{} {}", name(cell), name(next));
                }
            }
        }
    }

    /// Another client must show the same colours: these are its check.
    #[test]
    fn colours_stay_as_other_clients_know_them() {
        let corners = [0, 29, 225, 450, 479].map(colour);
        assert_eq!(corners, COLOURS);
    }
    const COLOURS: [[u8; 3]; 5] = [
        [255, 212, 224],
        [255, 211, 232],
        [0, 166, 145],
        [111, 0, 55],
        [107, 0, 72],
    ];
}
