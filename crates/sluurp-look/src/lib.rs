//! `sluurp look`: what a screenshot's layout measures — its elements, the
//! room inside its surfaces, the gaps between neighbours, the lines things
//! align on, and what is nearly but not quite in line or in step.
//!
//! Classic computer vision, no model: an interface is flat colour, so each
//! region's background is its commonest colour, "ink" is what differs from
//! it, and the layout is found by cutting along empty rows and columns in
//! turn (recursive XY-cut, as document layout analysis does). A region in
//! a colour of its own, or framed by a border, is a surface (a card, a
//! field, a dialog); what is inside it, trimmed, gives its padding.
//!
//! Measured in CSS pixels: a screenshot taken at 2× is `--scale 2`.

use image::{Rgba, RgbaImage};

pub mod relayout;
pub mod settle;
use serde::Serialize;
use std::collections::HashMap;

/// Colours further apart than this (summed over R, G, B) are ink on a background.
const INK: i32 = 30;

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    fn right(&self) -> u32 {
        self.x + self.w
    }
    fn bottom(&self) -> u32 {
        self.y + self.h
    }
}

#[derive(Debug, Serialize)]
pub struct Node {
    pub id: usize,
    /// "surface" (a colour or a border of its own), "group", or "element".
    pub kind: &'static str,
    pub rect: Rect,
    /// Its background, as #rrggbb.
    pub background: String,
    /// For a surface: the room between its edge and what is in it — top, right, bottom, left.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub padding: Option<[f32; 4]>,
    /// How its children are stacked: "column" (one above another) or "row".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow: Option<&'static str>,
    pub children: Vec<usize>,
    #[serde(skip)]
    pub(crate) parent: Option<usize>,
    #[serde(skip)]
    pub(crate) rgb: [u8; 3],
    /// Its border's (or shadow's) depth, in device pixels.
    #[serde(skip)]
    pub(crate) frame: u32,
    /// For a surface: the box round what is in it.
    #[serde(skip)]
    pub(crate) content: Option<Rect>,
    /// Its corners' radius, in device pixels.
    #[serde(skip)]
    pub(crate) radius: u32,
    /// Its border's colour, when it has a thin one (not a shadow).
    #[serde(skip)]
    pub(crate) stroke: Option<[u8; 3]>,
}

#[derive(Debug, Serialize)]
pub struct Gap {
    /// The node whose children these are.
    pub parent: usize,
    pub between: [usize; 2],
    /// "column" (vertical room between stacked things) or "row".
    pub flow: &'static str,
    pub size: f32,
}

#[derive(Debug, Serialize)]
pub struct Line {
    /// "left", "right", "top" or "centre-x".
    pub edge: &'static str,
    pub at: f32,
    pub nodes: Vec<usize>,
}

#[derive(Debug, Serialize)]
pub struct Finding {
    /// "near-miss", "uneven-gaps", "odd-gap", "uneven-padding", "off-grid".
    pub kind: &'static str,
    pub nodes: Vec<usize>,
    pub message: String,
    /// For a near-miss: how far (device pixels) to move it onto its line.
    #[serde(skip)]
    pub(crate) shift: f32,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub nodes: Vec<Node>,
    pub gaps: Vec<Gap>,
    pub lines: Vec<Line>,
    /// The gap sizes used, commonest first: [size, how often].
    pub spacing: Vec<(f32, usize)>,
    pub findings: Vec<Finding>,
    /// Where its weight (dark ink) sits, from the middle of what it holds, as
    /// a share of its width and height: 0 is centred, -0.5 all left or up.
    pub weight: [f32; 2],
}

struct Look<'a> {
    img: &'a RgbaImage,
    scale: f32,
    /// A rounded surface's corners, outside its curve: not ink of what is inside.
    holes: Vec<Rect>,
    nodes: Vec<Node>,
    gaps: Vec<Gap>,
}

fn dist(a: [u8; 3], b: [u8; 3]) -> i32 {
    (a[0] as i32 - b[0] as i32).abs() + (a[1] as i32 - b[1] as i32).abs() + (a[2] as i32 - b[2] as i32).abs()
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

impl<'a> Look<'a> {
    fn px(&self, x: u32, y: u32) -> [u8; 3] {
        let p = self.img.get_pixel(x, y).0;
        // Transparent is taken as white, as a screenshot's page would be.
        if p[3] == 255 {
            [p[0], p[1], p[2]]
        } else {
            let a = p[3] as u32;
            let mix = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
            [mix(p[0]), mix(p[1]), mix(p[2])]
        }
    }

    fn css(&self, v: u32) -> f32 {
        (v as f32 / self.scale * 10.0).round() / 10.0
    }

    /// A region's background: its commonest colour.
    fn background(&self, r: Rect) -> [u8; 3] {
        let step = if (r.w as u64 * r.h as u64) > 200_000 { 3 } else { 1 };
        let mut counts: HashMap<[u8; 3], u32> = HashMap::new();
        let mut y = r.y;
        while y < r.bottom() {
            let mut x = r.x;
            while x < r.right() {
                *counts.entry(self.px(x, y)).or_default() += 1;
                x += step;
            }
            y += step;
        }
        counts.into_iter().max_by_key(|(_, n)| *n).map(|(c, _)| c).unwrap_or([255, 255, 255])
    }

    fn ink(&self, x: u32, y: u32, bg: [u8; 3]) -> bool {
        dist(self.px(x, y), bg) > INK && !self.holes.iter().any(|h| x >= h.x && x < h.right() && y >= h.y && y < h.bottom())
    }

    /// A rounded surface's corner radius: how far in from its corner, along
    /// the diagonal, the colour outside it goes on (the arc is 0.29r in).
    fn radius(&self, r: Rect) -> u32 {
        let outside = self.px(r.x, r.y);
        let mut k = 0;
        while k < r.w.min(r.h) / 2 && dist(self.px(r.x + k, r.y + k), outside) <= INK {
            k += 1;
        }
        if k == 0 { 0 } else { ((k as f32) / 0.29).ceil() as u32 }
    }

    /// Ink per row and per column of a region.
    fn profiles(&self, r: Rect, bg: [u8; 3]) -> (Vec<u32>, Vec<u32>) {
        let mut rows = vec![0u32; r.h as usize];
        let mut cols = vec![0u32; r.w as usize];
        for y in 0..r.h {
            for x in 0..r.w {
                if self.ink(r.x + x, r.y + y, bg) {
                    rows[y as usize] += 1;
                    cols[x as usize] += 1;
                }
            }
        }
        (rows, cols)
    }

    /// The box round a region's ink.
    fn trim(&self, r: Rect, bg: [u8; 3]) -> Option<Rect> {
        let (rows, cols) = self.profiles(r, bg);
        let top = rows.iter().position(|&n| n > 0)? as u32;
        let bottom = rows.iter().rposition(|&n| n > 0)? as u32;
        let left = cols.iter().position(|&n| n > 0)? as u32;
        let right = cols.iter().rposition(|&n| n > 0)? as u32;
        Some(Rect { x: r.x + left, y: r.y + top, w: right - left + 1, h: bottom - top + 1 })
    }

    /// A frame round a box: how thick, if its four edges are (nearly) all ink.
    fn border(&self, r: Rect, bg: [u8; 3]) -> Option<u32> {
        if r.w < 12 || r.h < 12 {
            return None;
        }
        // Rounded corners are left out: only the straight middle of each edge counts.
        let full_row = |y: u32| {
            let (a, b) = (r.x + r.w / 8, r.right() - r.w / 8);
            (a..b).filter(|&x| self.ink(x, y, bg)).count() as f32 >= (b - a) as f32 * 0.9
        };
        let full_col = |x: u32| {
            let (a, b) = (r.y + r.h / 8, r.bottom() - r.h / 8);
            (a..b).filter(|&y| self.ink(x, y, bg)).count() as f32 >= (b - a) as f32 * 0.9
        };
        if !(full_row(r.y) && full_row(r.bottom() - 1) && full_col(r.x) && full_col(r.right() - 1)) {
            return None;
        }
        // A border, or a shadow's soft edge: as deep as it is ink all round.
        let deepest = (32.0 * self.scale) as u32;
        let mut t = 1;
        while t < deepest && t * 2 < r.h && full_row(r.y + t) && full_col(r.x + t) {
            t += 1;
        }
        // A frame of ink throughout is a filled box, not a border.
        if t * 2 >= r.h.min(r.w) {
            return None;
        }
        Some(t)
    }

    /// Where a region breaks along empty rows (else columns): its parts, trimmed along the cut.
    fn cut(&self, r: Rect, bg: [u8; 3]) -> Option<(&'static str, Vec<Rect>)> {
        let (rows, cols) = self.profiles(r, bg);
        // Between lines of text a row or two is empty; between words, a few
        // columns are — so a column cut asks for more room than a row cut.
        let row_gap = (2.0 * self.scale).round() as usize;
        let col_gap = (10.0 * self.scale).round() as usize;
        let runs = |profile: &[u32], least: usize| -> Vec<(u32, u32)> {
            let mut parts = vec![];
            let mut start: Option<usize> = None;
            let mut empty = 0usize;
            for (i, &n) in profile.iter().enumerate() {
                if n > 0 {
                    if start.is_none() {
                        start = Some(i);
                    } else if empty >= least {
                        parts.push((start.unwrap() as u32, (i - empty) as u32));
                        start = Some(i);
                    }
                    empty = 0;
                } else if start.is_some() {
                    empty += 1;
                }
            }
            if let Some(s) = start {
                parts.push((s as u32, (profile.len() - empty) as u32));
            }
            parts
        };
        let bands = runs(&rows, row_gap);
        if bands.len() > 1 {
            return Some(("column", bands.into_iter().map(|(a, b)| Rect { x: r.x, y: r.y + a, w: r.w, h: b - a }).collect()));
        }
        let columns = runs(&cols, col_gap);
        if columns.len() > 1 {
            return Some(("row", columns.into_iter().map(|(a, b)| Rect { x: r.x + a, y: r.y, w: b - a, h: r.h }).collect()));
        }
        None
    }

    fn push(&mut self, kind: &'static str, rect: Rect, bg: [u8; 3], parent: Option<usize>) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node { id, kind, rect, background: hex(bg), padding: None, flow: None, children: vec![], parent, rgb: bg, frame: 0, content: None, radius: 0, stroke: None });
        if let Some(p) = parent {
            self.nodes[p].children.push(id);
        }
        id
    }

    /// What a region holds: a surface, a group of parts, or one element.
    fn node(&mut self, r: Rect, parent_bg: Option<[u8; 3]>, parent: Option<usize>, depth: u32) -> Option<usize> {
        if r.w == 0 || r.h == 0 {
            return None;
        }
        let bg = self.background(r);
        let big = r.w as f32 >= 16.0 * self.scale && r.h as f32 >= 16.0 * self.scale;
        // A region in a colour of its own is a surface; its box is itself.
        if let Some(pb) = parent_bg {
            if big && dist(bg, pb) > INK {
                let surface = self.push("surface", r, bg, parent);
                self.fill(surface, r, r, bg, depth);
                return Some(surface);
            }
        }
        let outer = self.trim(r, bg)?;
        if let Some(t) = self.border(outer, bg) {
            let surface = self.push("surface", outer, bg, parent);
            self.nodes[surface].frame = t;
            let inner = Rect { x: outer.x + t, y: outer.y + t, w: outer.w - 2 * t, h: outer.h - 2 * t };
            self.fill(surface, outer, inner, bg, depth);
            return Some(surface);
        }
        if depth > 24 {
            return Some(self.push("element", outer, bg, parent));
        }
        match self.cut(outer, bg) {
            Some((flow, parts)) => {
                let group = self.push("group", outer, bg, parent);
                self.nodes[group].flow = Some(flow);
                self.parts(group, flow, parts, bg, depth);
                Some(group)
            }
            None => Some(self.push("element", outer, bg, parent)),
        }
    }

    /// A surface's inside: its padding, and its parts.
    fn fill(&mut self, surface: usize, edge: Rect, inside: Rect, bg: [u8; 3], depth: u32) {
        let rad = self.radius(edge);
        self.nodes[surface].radius = if rad * 2 < edge.w.min(edge.h) { rad } else { edge.w.min(edge.h) / 2 };
        let t = self.nodes[surface].frame;
        if (1..=3).contains(&t) {
            self.nodes[surface].stroke = Some(self.px(edge.x + edge.w / 2, edge.y + t / 2));
        }
        if rad > 1 && rad * 2 < edge.w.min(edge.h) {
            let c = rad;
            for (x, y) in [(edge.x, edge.y), (edge.right() - c, edge.y), (edge.x, edge.bottom() - c), (edge.right() - c, edge.bottom() - c)] {
                self.holes.push(Rect { x, y, w: c, h: c });
            }
        }
        let Some(content) = self.trim(inside, bg) else { return };
        self.nodes[surface].content = Some(content);
        self.nodes[surface].padding = Some([
            self.css(content.y - edge.y),
            self.css(edge.right() - content.right()),
            self.css(edge.bottom() - content.bottom()),
            self.css(content.x - edge.x),
        ]);
        match self.cut(content, bg) {
            Some((flow, parts)) => {
                self.nodes[surface].flow = Some(flow);
                self.parts(surface, flow, parts, bg, depth);
            }
            None => {
                self.node(content, None, Some(surface), depth + 1);
            }
        }
    }

    fn parts(&mut self, parent: usize, flow: &'static str, parts: Vec<Rect>, bg: [u8; 3], depth: u32) {
        let mut prev: Option<(usize, Rect)> = None;
        for part in parts {
            let Some(id) = self.node(part, Some(bg), Some(parent), depth + 1) else { continue };
            if let Some((pid, pr)) = prev {
                let size = if flow == "column" { part.y.saturating_sub(pr.bottom()) } else { part.x.saturating_sub(pr.right()) };
                self.gaps.push(Gap { parent, between: [pid, id], flow, size: self.css(size) });
            }
            prev = Some((id, part));
        }
    }
}

/// Values within `tolerance` of each other, grouped: (their mean, the indices).
pub(crate) fn clusters(values: &[(f32, usize)], tolerance: f32) -> Vec<(f32, Vec<usize>)> {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let mut out: Vec<(f32, Vec<usize>)> = vec![];
    let mut group: Vec<(f32, usize)> = vec![];
    for v in sorted {
        if let Some(last) = group.last() {
            if v.0 - last.0 > tolerance {
                let mean = group.iter().map(|g| g.0).sum::<f32>() / group.len() as f32;
                out.push((mean, group.iter().map(|g| g.1).collect()));
                group.clear();
            }
        }
        group.push(v);
    }
    if !group.is_empty() {
        let mean = group.iter().map(|g| g.0).sum::<f32>() / group.len() as f32;
        out.push((mean, group.iter().map(|g| g.1).collect()));
    }
    out
}

/// Measure a screenshot. `scale`: device pixels per CSS pixel.
pub fn look(img: &RgbaImage, scale: f32) -> Report {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let mut l = Look { img, scale, holes: vec![], nodes: vec![], gaps: vec![] };
    let whole = Rect { x: 0, y: 0, w: img.width(), h: img.height() };
    l.node(whole, None, None, 0);
    let Look { nodes, gaps, .. } = l;
    let css = |v: u32| (v as f32 / scale * 10.0).round() / 10.0;

    // Alignment: the edges several things share.
    let mut lines = vec![];
    let mut findings = vec![];
    let placed: Vec<&Node> = nodes.iter().filter(|n| n.kind != "group" && n.parent.is_some()).collect();
    for (edge, of) in [
        ("left", (|r: &Rect| r.x as f32) as fn(&Rect) -> f32),
        ("right", |r: &Rect| r.right() as f32),
        ("centre-x", |r: &Rect| r.x as f32 + r.w as f32 / 2.0),
    ] {
        let values: Vec<(f32, usize)> = placed.iter().map(|n| (of(&n.rect) / scale, n.id)).collect();
        let groups = clusters(&values, 0.6);
        let strong: Vec<&(f32, Vec<usize>)> = groups.iter().filter(|g| g.1.len() >= 3).collect();
        for g in &strong {
            lines.push(Line { edge, at: (g.0 * 10.0).round() / 10.0, nodes: g.1.clone() });
        }
        // Nearly on a line others share: most often a slip, not a choice.
        // (Right edges of text are ragged by nature: surfaces only.)
        for (v, id) in &values {
            // Boxes only: text starts where its first letter's ink does, a
            // pixel or two in from where it was set, which is no slip.
            if nodes[*id].kind != "surface" {
                continue;
            }
            if edge == "centre-x" {
                continue;
            }
            if let Some(g) = strong.iter().find(|g| {
                let d = (g.0 - v).abs();
                d >= 1.0 && d <= 3.0 && !g.1.contains(id)
            }) {
                findings.push(Finding {
                    kind: "near-miss",
                    nodes: vec![*id],
                    message: format!("#{id}'s {edge} edge is at {:.1}, {:.1}px off the line at {:.1} that {} others share", v, (g.0 - v).abs(), g.0, g.1.len()),
                    shift: if edge == "left" { (g.0 - v) * scale } else { 0.0 },
                });
            }
        }
    }

    // A column missed: something wide (a button, a line of text) set on the
    // edge the small things of a list (its icons) share, where the wide things
    // like it start further in — as a person moving "Add a column" under the
    // names, not the icons, showed (a relayout).
    {
        let css_w = |n: &Node| n.rect.w as f32 / scale;
        let left = |n: &Node| n.rect.x as f32 / scale;
        let values: Vec<(f32, usize)> = placed.iter().map(|n| (left(n), n.id)).collect();
        let columns = clusters(&values, 0.6);
        // A column of wide things (fields, text), and one of small ones (icons).
        let wide: Vec<f32> = columns.iter().filter(|c| c.1.len() >= 3 && c.1.iter().filter(|id| css_w(&nodes[**id]) > 48.0).count() * 2 > c.1.len()).map(|c| c.0).collect();
        let mut missed: HashMap<usize, (f32, f32)> = HashMap::new();
        for to in &wide {
            // The gutter before it: small things (icons) left of it, three or
            // more, their edges a pixel or two apart as glyphs' ink is.
            let small: Vec<&Node> = placed.iter().copied().filter(|n| css_w(n) <= 24.0 && n.rect.h as f32 / scale <= 24.0 && (n.rect.right() as f32) / scale <= *to && *to - left(n) <= 64.0).collect();
            if small.len() < 3 {
                continue;
            }
            let (g0, g1) = small.iter().fold((f32::MAX, f32::MIN), |(a, b), n| (a.min(left(n)), b.max((n.rect.right() as f32) / scale)));
            // The rows it runs down: from the first icon to one row past the last.
            let (t0, t1) = small.iter().fold((f32::MAX, f32::MIN), |(a, b), n| (a.min(n.rect.y as f32 / scale), b.max(n.rect.bottom() as f32 / scale)));
            for n in &placed {
                let (x, y) = (left(n), n.rect.y as f32 / scale);
                if css_w(n) <= 48.0 || x < g0 - 6.0 || x > g1 || *to - x < 8.0 || y < t0 - 8.0 || y > t1 + 64.0 {
                    continue;
                }
                // Once each, to the nearest line.
                if missed.get(&n.id).is_none_or(|(_, t)| *to < *t) {
                    missed.insert(n.id, (x, *to));
                }
            }
        }
        let _ = columns;
        let mut list: Vec<_> = missed.into_iter().collect();
        list.sort_by_key(|(id, _)| *id);
        for (id, (x, to)) in list {
            findings.push(Finding {
                kind: "column-miss",
                nodes: vec![id],
                message: format!("#{id} starts at {x:.0}, in the icons' gutter; the things like it start at {to:.0}"),
                shift: (to - x) * scale,
            });
        }
    }

    // Spacing: the gap sizes used, and any that is almost, but not, a common one.
    let mut counts: HashMap<i32, usize> = HashMap::new();
    for g in &gaps {
        *counts.entry(g.size.round() as i32).or_default() += 1;
    }
    let mut spacing: Vec<(f32, usize)> = counts.iter().map(|(k, v)| (*k as f32, *v)).collect();
    spacing.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.partial_cmp(&b.0).unwrap()));
    for g in &gaps {
        let size = g.size.round() as i32;
        if counts[&size] > 2 {
            continue;
        }
        if let Some((common, n)) = counts.iter().filter(|(k, n)| **n >= 3 && (**k - size).abs() >= 1 && (**k - size).abs() <= 2).max_by_key(|(_, n)| **n) {
            findings.push(Finding {
                kind: "odd-gap",
                nodes: g.between.to_vec(),
                message: format!("the gap between #{} and #{} is {}px, where {}px is used {} times", g.between[0], g.between[1], g.size, common, n),
                shift: 0.0,
            });
        }
    }
    // Siblings stacked in step: their gaps should be one size.
    let mut by_parent: HashMap<usize, Vec<&Gap>> = HashMap::new();
    for g in &gaps {
        by_parent.entry(g.parent).or_default().push(g);
    }
    for (parent, list) in &by_parent {
        if list.len() < 2 {
            continue;
        }
        let sizes: Vec<f32> = list.iter().map(|g| g.size).collect();
        let (lo, hi) = sizes.iter().fold((f32::MAX, f32::MIN), |(a, b), &s| (a.min(s), b.max(s)));
        if hi - lo >= 1.5 && hi - lo <= 6.0 {
            findings.push(Finding {
                kind: "uneven-gaps",
                nodes: vec![*parent],
                message: format!("#{parent}'s {} {}s are spaced {:?}px apart: nearly, not quite, even", list.len() + 1, if list[0].flow == "column" { "row" } else { "column" }, sizes),
                shift: 0.0,
            });
        }
    }
    // Surfaces whose room above and below differ by a little.
    for n in &nodes {
        if let Some([t, _, b, _]) = n.padding {
            if (t - b).abs() >= 1.5 && (t - b).abs() <= 8.0 && n.rect.h as f32 / scale <= 120.0 {
                findings.push(Finding { kind: "uneven-padding", nodes: vec![n.id], message: format!("#{} has {t}px above its content and {b}px below", n.id), shift: 0.0 });
            }
        }
    }
    // Off a 4px grid (not an error, a question).
    let small: Vec<&(f32, usize)> = spacing.iter().filter(|(s, _)| *s >= 4.0 && *s <= 64.0).collect();
    let off: Vec<String> = small.iter().filter(|(s, _)| (*s as i32) % 4 != 0).map(|(s, n)| format!("{s}×{n}")).collect();
    if !small.is_empty() && off.len() * 2 > small.len() {
        findings.push(Finding { kind: "off-grid", nodes: vec![], message: format!("most gaps are off a 4px grid: {}", off.join(" ")), shift: 0.0 });
    }

    // Its weight: each pixel as heavy as it is dark against the background,
    // over what the outermost surface holds (not its frame or shadow).
    let weight = {
        let root = &nodes[0];
        // The whole layout: the outermost surface's inside, else everything drawn.
        let r = if root.kind == "surface" { root.content.unwrap_or(root.rect) } else { root.rect };
        let bg = root.rgb;
        let (mut m, mut mx, mut my) = (0.0f64, 0.0f64, 0.0f64);
        let step = if (r.w as u64 * r.h as u64) > 400_000 { 2 } else { 1 };
        let mut y = r.y;
        while y < r.bottom() {
            let mut x = r.x;
            while x < r.right() {
                let p = img.get_pixel(x, y).0;
                let d = dist([p[0], p[1], p[2]], bg) as f64;
                if d > INK as f64 {
                    m += d;
                    mx += d * x as f64;
                    my += d * y as f64;
                }
                x += step;
            }
            y += step;
        }
        if m == 0.0 {
            [0.0, 0.0]
        } else {
            let cx = r.x as f64 + r.w as f64 / 2.0;
            let cy = r.y as f64 + r.h as f64 / 2.0;
            [((mx / m - cx) / r.w.max(1) as f64) as f32, ((my / m - cy) / r.h.max(1) as f64) as f32]
        }
    };
    Report { width: css(img.width()), height: css(img.height()), scale, nodes, gaps, lines, spacing, findings, weight }
}

/// The screenshot with what was measured drawn over it: surfaces green,
/// elements blue, gaps magenta, the lines shared faint, the slips red.
pub fn overlay(img: &RgbaImage, report: &Report) -> RgbaImage {
    let mut out = img.clone();
    let s = report.scale;
    let blend = |out: &mut RgbaImage, x: u32, y: u32, c: [u8; 3], a: f32| {
        if x >= out.width() || y >= out.height() {
            return;
        }
        let p = out.get_pixel_mut(x, y);
        for i in 0..3 {
            p.0[i] = (p.0[i] as f32 * (1.0 - a) + c[i] as f32 * a) as u8;
        }
        p.0[3] = 255;
    };
    let frame = |out: &mut RgbaImage, r: &Rect, c: [u8; 3], a: f32, t: u32| {
        for k in 0..t {
            for x in r.x..r.right() {
                blend(out, x, r.y + k, c, a);
                blend(out, x, r.bottom().saturating_sub(1 + k), c, a);
            }
            for y in r.y..r.bottom() {
                blend(out, r.x + k, y, c, a);
                blend(out, r.right().saturating_sub(1 + k), y, c, a);
            }
        }
    };
    for line in &report.lines {
        if line.nodes.len() < 4 {
            continue;
        }
        let x = (line.at * s) as u32;
        if line.edge == "left" || line.edge == "right" {
            for y in 0..out.height() {
                blend(&mut out, x, y, [0, 180, 220], 0.25);
            }
        }
    }
    for g in &report.gaps {
        let (a, b) = (&report.nodes[g.between[0]].rect, &report.nodes[g.between[1]].rect);
        if g.flow == "column" {
            let (x0, x1) = (a.x.max(b.x), a.right().min(b.right()).max(a.x.max(b.x) + 1));
            for y in a.bottom()..b.y {
                for x in x0..x1 {
                    blend(&mut out, x, y, [230, 0, 160], 0.12);
                }
            }
        } else {
            let (y0, y1) = (a.y.max(b.y), a.bottom().min(b.bottom()).max(a.y.max(b.y) + 1));
            for x in a.right()..b.x {
                for y in y0..y1 {
                    blend(&mut out, x, y, [230, 0, 160], 0.18);
                }
            }
        }
    }
    for n in &report.nodes {
        match n.kind {
            "surface" if n.parent.is_some() => frame(&mut out, &n.rect, [0, 170, 60], 0.8, (s as u32).max(1)),
            "element" => frame(&mut out, &n.rect, [30, 90, 255], 0.55, 1),
            _ => {}
        }
    }
    for f in &report.findings {
        for id in &f.nodes {
            if f.kind == "near-miss" || f.kind == "uneven-padding" {
                frame(&mut out, &report.nodes[*id].rect, [235, 20, 20], 0.9, (2.0 * s) as u32);
            }
        }
    }
    let _ = Rgba([0u8; 4]);
    out
}

/// For people: what was found, a line each.
pub fn summary(report: &Report) -> String {
    let count = |k: &str| report.nodes.iter().filter(|n| n.kind == k).count();
    let mut out = format!(
        "{}×{} at {}×: {} surfaces, {} elements, {} gaps, {} shared edges\n",
        report.width, report.height, report.scale, count("surface"), count("element"), report.gaps.len(), report.lines.len()
    );
    let scale: Vec<String> = report.spacing.iter().take(8).map(|(s, n)| format!("{s}px×{n}")).collect();
    out += &format!("spacing: {}\n", scale.join("  "));
    for n in &report.nodes {
        if let (Some(p), true) = (n.padding, n.parent.is_some()) {
            out += &format!("surface #{} {}×{} at {},{}: padding {} {} {} {}\n", n.id, n.rect.w as f32 / report.scale, n.rect.h as f32 / report.scale, n.rect.x as f32 / report.scale, n.rect.y as f32 / report.scale, p[0], p[1], p[2], p[3]);
        }
    }
    // Proportions: surfaces near the golden rectangle (1.618), or a musical ratio.
    let named = [(1.618, "golden"), (1.5, "fifth 3:2"), (1.333, "fourth 4:3"), (1.6, "minor sixth 8:5"), (2.0, "octave 2:1"), (1.0, "square")];
    for n in &report.nodes {
        if n.kind != "surface" || n.parent.is_none() || n.rect.w < 40 || n.rect.h < 40 {
            continue;
        }
        let ratio = n.rect.w.max(n.rect.h) as f32 / n.rect.w.min(n.rect.h) as f32;
        if let Some((_, what)) = named.iter().find(|(r, _)| (ratio / r - 1.0).abs() < 0.02) {
            out += &format!("proportion: #{} is {:.3} — {what}\n", n.id, ratio);
        }
    }
    if report.findings.is_empty() {
        out += "nothing out of line\n";
    }
    for f in &report.findings {
        out += &format!("{}: {}\n", f.kind, f.message);
    }
    out
}
