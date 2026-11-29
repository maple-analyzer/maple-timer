//! 카드 배치와 창 크기·위치 계산. Win32·Slint와 무관한 순수 계산이다.
//!
//! - 화면은 3열 × 2행 고정 칸이다. 켜진 카드가 하나도 없는 열·행은 접힌다.
//! - 창 크기 = 카드 한 장 크기 × 열·행 수 + 여백. 사용자가 정하는 것은 카드 한 장 크기다.
//! - 창 자리는 고정 꼭짓점 하나(어느 꼭짓점인지 + 그 화면 좌표)로 기억한다.
//!
//! 카드 크기와 고정 꼭짓점은 창을 끌어 옮기거나 크기를 바꾸고 마우스를 놓을 때만 바뀐다.
//! 카드를 켜고 끌 때는 둘 다 그대로라서, 몇 번을 켜고 꺼도 같은 줄 수면 창이 정확히 같은 자리·크기로 돌아온다.

use serde::{Deserialize, Serialize};

pub const COLS: usize = 3;
pub const ROWS: usize = 2;
pub const CELLS: usize = COLS * ROWS;

/// k = 1일 때의 카드 한 장 크기, 카드 사이·바깥 여백, 제목줄 높이 (논리 px).
/// ui/app.slint의 같은 이름 값들과 같아야 한다.
pub const BASE_CARD: (f32, f32) = (124.0, 74.0);
pub const PAD: f32 = 4.0;
pub const BAR: f32 = 20.0;
/// 가장 작은 배율. 2×2일 때 창이 약 360×250이 되는 값.
pub const MIN_SCALE: f32 = 250.0 / 180.0;

/// 접히고 남은 열·행 수
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
}

/// 칸별 자리 (접힌 뒤의 열, 행). 꺼진 칸은 None.
pub type Cells = [Option<(usize, usize)>; CELLS];

/// 켜진 칸으로 배치를 정한다. 칸 i의 원래 자리는 (열 i % 3, 행 i / 3).
/// 켜진 카드가 없는 열·행은 빼고 남은 줄끼리 앞으로 당긴다.
pub fn arrange(enabled: [bool; CELLS]) -> (Grid, Cells) {
    let col_used: [bool; COLS] = std::array::from_fn(|c| (0..ROWS).any(|r| enabled[r * COLS + c]));
    let row_used: [bool; ROWS] = std::array::from_fn(|r| (0..COLS).any(|c| enabled[r * COLS + c]));
    // 앞에 남아 있는 줄 수 = 접힌 뒤의 번호
    let new_col = |c: usize| col_used[..c].iter().filter(|&&u| u).count();
    let new_row = |r: usize| row_used[..r].iter().filter(|&&u| u).count();
    let cells = std::array::from_fn(|i| enabled[i].then(|| (new_col(i % COLS), new_row(i / COLS))));
    let count = |used: &[bool]| used.iter().filter(|&&u| u).count().max(1);
    (Grid { cols: count(&col_used), rows: count(&row_used) }, cells)
}

/// 카드 한 장 크기 (논리 px)
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CardSize {
    pub width: f32,
    pub height: f32,
}

impl CardSize {
    pub fn min() -> Self {
        Self { width: BASE_CARD.0 * MIN_SCALE, height: BASE_CARD.1 * MIN_SCALE }
    }

    /// 화면 작업 영역(논리 px)에서 허용하는 가장 큰 카드: 6칸이 다 켜져도 창이 화면의 4분의 1
    /// (가로 절반 × 세로 절반) 이하. 이러면 화면 안에 있는 창은 카드를 켜고 꺼서 늘어나도 화면을 넘지 않는다
    /// (가까운 끝을 고정하니 반대쪽에 늘 화면의 절반 이상이 남는다).
    pub fn max_for(area: (f32, f32)) -> Self {
        let full = Grid { cols: COLS, rows: ROWS }.card_of_window(area.0 / 2.0, area.1 / 2.0);
        let min = Self::min();
        Self { width: full.width.max(min.width), height: full.height.max(min.height) }
    }

    /// 가로·세로 각각 `max` 이하로
    pub fn limited(self, max: Self) -> Self {
        Self { width: self.width.min(max.width), height: self.height.min(max.height) }
    }

    /// 글자·여백 배율. 카드가 기준 비율보다 길쭉하면 짧은 쪽에 맞춘다.
    pub fn scale(self) -> f32 {
        (self.width / BASE_CARD.0).min(self.height / BASE_CARD.1)
    }

    /// 최소 크기 이상으로. 말이 안 되는 값(NaN, 음수, 비정상적으로 큰 값)은 버린다.
    pub fn sanitized(self) -> Option<Self> {
        let ok = |v: f32| v.is_finite() && v > 0.0 && v < 10_000.0;
        let min = Self::min();
        (ok(self.width) && ok(self.height))
            .then(|| Self { width: self.width.max(min.width), height: self.height.max(min.height) })
    }
}

impl Grid {
    /// k = 1일 때의 창 크기
    pub fn base_window(self) -> (f32, f32) {
        let (c, r) = (self.cols as f32, self.rows as f32);
        (c * BASE_CARD.0 + (c + 1.0) * PAD, BAR + r * BASE_CARD.1 + (r + 1.0) * PAD)
    }

    pub fn min_window(self) -> (f32, f32) {
        let (w, h) = self.base_window();
        (w * MIN_SCALE, h * MIN_SCALE)
    }

    /// 창 크기 → 카드 한 장 크기. ui/app.slint가 카드를 놓는 계산과 같다.
    pub fn card_of_window(self, width: f32, height: f32) -> CardSize {
        let (c, r) = (self.cols as f32, self.rows as f32);
        let (bw, bh) = self.base_window();
        let k = (width / bw).min(height / bh);
        CardSize { width: (width - (c + 1.0) * PAD * k) / c, height: (height - BAR * k - (r + 1.0) * PAD * k) / r }
    }

    /// 카드 한 장 크기 → 창 크기. `card_of_window`의 역계산.
    pub fn window_of_card(self, card: CardSize) -> (f32, f32) {
        let (c, r) = (self.cols as f32, self.rows as f32);
        let k = card.scale();
        (c * card.width + (c + 1.0) * PAD * k, BAR * k + r * card.height + (r + 1.0) * PAD * k)
    }
}

/// 화면 사각형 (물리 px)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(self) -> i32 {
        self.right - self.left
    }

    pub fn height(self) -> i32 {
        self.bottom - self.top
    }

    /// 크기는 그대로 두고 `area` 안으로 옮긴다. `area`보다 크면 왼쪽·위를 맞춘다.
    pub fn clamped_into(self, area: Rect) -> Rect {
        let fit = |p: i32, len: i32, lo: i32, hi: i32| p.min(hi - len).max(lo);
        let left = fit(self.left, self.width(), area.left, area.right);
        let top = fit(self.top, self.height(), area.top, area.bottom);
        Rect { left, top, right: left + self.width(), bottom: top + self.height() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// 창의 고정 꼭짓점: 어느 꼭짓점인지와 그 화면 좌표 (물리 px)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub corner: Corner,
    pub x: i32,
    pub y: i32,
}

impl Anchor {
    /// 창이 놓인 자리에서 고정할 꼭짓점을 고른다.
    /// 가로는 작업 영역의 왼쪽·오른쪽 끝 중 가까운 쪽, 세로는 위·아래 중 가까운 쪽 (같으면 왼쪽·위).
    pub fn of(window: Rect, area: Rect) -> Self {
        let right = area.right - window.right < window.left - area.left;
        let bottom = area.bottom - window.bottom < window.top - area.top;
        let corner = match (right, bottom) {
            (false, false) => Corner::TopLeft,
            (true, false) => Corner::TopRight,
            (false, true) => Corner::BottomLeft,
            (true, true) => Corner::BottomRight,
        };
        Self {
            corner,
            x: if right { window.right } else { window.left },
            y: if bottom { window.bottom } else { window.top },
        }
    }

    /// 이 꼭짓점을 고정했을 때 `size` (물리 px) 크기 창의 자리
    pub fn rect(self, size: (i32, i32)) -> Rect {
        let right = matches!(self.corner, Corner::TopRight | Corner::BottomRight);
        let bottom = matches!(self.corner, Corner::BottomLeft | Corner::BottomRight);
        let left = if right { self.x - size.0 } else { self.x };
        let top = if bottom { self.y - size.1 } else { self.y };
        Rect { left, top, right: left + size.0, bottom: top + size.1 }
    }
}

impl Anchor {
    /// 말이 안 되는 좌표는 버린다. 화면 밖인지는 창을 놓을 때 모니터 기준으로 다시 맞춘다.
    pub fn sanitized(self) -> Option<Self> {
        let ok = |v: i32| v.abs() < 100_000;
        (ok(self.x) && ok(self.y)).then_some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [bool; CELLS] = [true; CELLS];
    /// 기본값: 유부행(1)·파운틴(4) 꺼짐
    const DEFAULT: [bool; CELLS] = [true, false, true, true, false, true];

    fn area() -> Rect {
        Rect { left: 0, top: 0, right: 2560, bottom: 1392 }
    }

    #[test]
    fn default_cards_make_the_old_two_by_two() {
        let (grid, cells) = arrange(DEFAULT);
        assert_eq!(grid, Grid { cols: 2, rows: 2 });
        assert_eq!(cells, [Some((0, 0)), None, Some((1, 0)), Some((0, 1)), None, Some((1, 1))]);
    }

    #[test]
    fn single_off_card_leaves_a_hole_and_full_rows_collapse() {
        // 파운틴만 꺼짐: 3열 그대로, 그 자리만 빈칸
        let (grid, cells) = arrange([true, true, true, true, false, true]);
        assert_eq!(grid, Grid { cols: 3, rows: 2 });
        assert_eq!(cells[4], None);
        assert_eq!(cells[5], Some((2, 1)));
        // 아래 줄 전부 꺼짐: 1행으로 접힘
        let (grid, cells) = arrange([true, true, true, false, false, false]);
        assert_eq!(grid, Grid { cols: 3, rows: 1 });
        assert_eq!(cells[2], Some((2, 0)));
        // 하나만 켜짐: 1×1
        let (grid, cells) = arrange([false, false, false, false, false, true]);
        assert_eq!(grid, Grid { cols: 1, rows: 1 });
        assert_eq!(cells[5], Some((0, 0)));
        assert_eq!(arrange(ALL).0, Grid { cols: 3, rows: 2 });
    }

    #[test]
    fn two_by_two_min_window_matches_the_old_minimum() {
        let (w, h) = Grid { cols: 2, rows: 2 }.min_window();
        assert_eq!((w.round(), h.round()), (361.0, 250.0));
        assert_eq!(Grid { cols: 2, rows: 2 }.window_of_card(CardSize::min()), (w, h));
    }

    #[test]
    fn card_and_window_convert_both_ways() {
        let grid = Grid { cols: 2, rows: 2 };
        for (w, h) in [(402.0, 266.0), (361.0, 400.0), (900.0, 260.0)] {
            let (w2, h2) = grid.window_of_card(grid.card_of_window(w, h));
            assert!((w2 - w).abs() < 0.01 && (h2 - h).abs() < 0.01, "{w}x{h} -> {w2}x{h2}");
        }
    }

    /// 카드를 켜고 끌 때: 카드 크기와 배율(글자 크기)은 그대로, 창만 늘고 준다.
    #[test]
    fn toggling_keeps_card_size_and_scale() {
        let two = Grid { cols: 2, rows: 2 };
        let three = Grid { cols: 3, rows: 2 };
        let card = two.card_of_window(402.0, 266.0);
        let (w3, h3) = three.window_of_card(card);
        let card3 = three.card_of_window(w3, h3);
        assert!((card3.width - card.width).abs() < 0.01 && (card3.height - card.height).abs() < 0.01);
        assert!((card3.scale() - card.scale()).abs() < 1e-4);
        assert!(w3 > 402.0 && (h3 - 266.0).abs() < 0.01);
    }

    #[test]
    fn nearest_corner_is_chosen_per_axis() {
        let a = area();
        let rect = |l, t| Rect { left: l, top: t, right: l + 400, bottom: t + 266 };
        assert_eq!(Anchor::of(rect(0, 0), a).corner, Corner::TopLeft);
        assert_eq!(Anchor::of(rect(2160, 1126), a), Anchor { corner: Corner::BottomRight, x: 2560, y: 1392 });
        assert_eq!(Anchor::of(rect(2000, 100), a), Anchor { corner: Corner::TopRight, x: 2400, y: 100 });
        // 정확히 가운데면 왼쪽·위
        assert_eq!(Anchor::of(rect(1080, 563), a).corner, Corner::TopLeft);
    }

    /// 몇 번을 켜고 꺼도 같은 줄 수면 정확히 같은 자리·크기. 화면 끝·가운데·화면 밖에 걸친 경우 모두.
    #[test]
    fn toggling_back_returns_to_the_exact_rect() {
        let a = area();
        let grids = [
            Grid { cols: 2, rows: 2 },
            Grid { cols: 3, rows: 2 },
            Grid { cols: 3, rows: 1 },
            Grid { cols: 1, rows: 1 },
            Grid { cols: 2, rows: 2 },
        ];
        let px = |(w, h): (f32, f32)| (w.round() as i32, h.round() as i32);
        for (left, top) in [(0, 0), (2158, 1126), (1080, 563), (2400, -50), (-120, 700)] {
            let start = Rect { left, top, right: left + 402, bottom: top + 266 };
            let anchor = Anchor::of(start, a);
            let card = grids[0].card_of_window(402.0, 266.0);
            let rects: Vec<Rect> = grids.iter().map(|g| anchor.rect(px(g.window_of_card(card)))).collect();
            assert_eq!(rects[0], start, "at ({left}, {top})");
            assert_eq!(rects[4], start, "back at ({left}, {top})");
            // 고정 꼭짓점은 크기가 바뀌어도 제자리
            for r in &rects {
                let fixed_x =
                    if matches!(anchor.corner, Corner::TopRight | Corner::BottomRight) { r.right } else { r.left };
                assert_eq!(fixed_x, anchor.x);
            }
        }
    }

    /// 최대 크기 이하 카드 + 화면 안에 있는 창이면, 어떤 줄 수로 켜고 꺼도 화면을 넘지 않는다.
    #[test]
    fn capped_window_never_leaves_the_screen_when_toggling() {
        let a = area();
        let max = CardSize::max_for((a.width() as f32, a.height() as f32));
        let (w, h) = Grid { cols: COLS, rows: ROWS }.window_of_card(max);
        assert!(w <= a.width() as f32 / 2.0 + 0.01 && h <= a.height() as f32 / 2.0 + 0.01);

        let grids: Vec<Grid> = (1..=COLS).flat_map(|cols| (1..=ROWS).map(move |rows| Grid { cols, rows })).collect();
        let px = |(w, h): (f32, f32)| (w.round() as i32, h.round() as i32);
        // 가장 큰 카드로, 1×1 ~ 3×2의 모든 줄 수 쌍(시작 → 바뀐 뒤)을 확인한다.
        // 자리는 경곗값만 본다: 끝에 붙은 자리와 고정 꼭짓점이 바뀌는 가운데 근처.
        let card = max;
        for (from, to) in grids.iter().flat_map(|f| grids.iter().map(move |t| (f, t))) {
            let size = px(from.window_of_card(card));
            for (left, top) in boundary_spots(size, a) {
                let anchor = Anchor::of(Rect { left, top, right: left + size.0, bottom: top + size.1 }, a);
                let r = anchor.rect(px(to.window_of_card(card)));
                assert_eq!(r.clamped_into(a), r, "{from:?} → {to:?} at ({left}, {top})");
            }
        }
    }

    /// `size` 창을 `area` 안에 둘 수 있는 자리 중 경곗값: 가로·세로 각각 양 끝, 가운데와 그 ±1
    fn boundary_spots(size: (i32, i32), area: Rect) -> Vec<(i32, i32)> {
        let spots = |len: i32, room: i32| {
            let mid = (room - len) / 2;
            [0, 1, mid - 1, mid, mid + 1, room - len - 1, room - len]
        };
        let xs = spots(size.0, area.width());
        let ys = spots(size.1, area.height());
        xs.iter().flat_map(|&x| ys.iter().map(move |&y| (area.left + x, area.top + y))).collect()
    }

    #[test]
    fn rect_is_pulled_back_on_screen() {
        let a = area();
        let r = |l, t| Rect { left: l, top: t, right: l + 300, bottom: t + 200 };
        assert_eq!(r(100, 200).clamped_into(a), r(100, 200));
        assert_eq!(r(2500, 1300).clamped_into(a), r(2260, 1192));
        // 사라진 왼쪽 모니터 좌표(음수)면 왼쪽 끝으로
        assert_eq!(r(-1500, 50).clamped_into(a), r(0, 50));
    }
}
