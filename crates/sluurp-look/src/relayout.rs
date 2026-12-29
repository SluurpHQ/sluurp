//! Relayouts: the same screenshot with its spacing redone by a rule, drawn,
//! and scored — so they can be looked at side by side, best first.
//!
//! What moves: the vertical rhythm (the room between stacked things, and a
//! surface's room above and below what it holds) and the left edges that
//! nearly share a line. Widths and the order of things stay as they were;
//! each element is its own pixels, moved; a surface is stretched by its
//! plain rows, so its border, corners and shadow stay whole.
//!
//! The rules:
//! - original: as it is, scored the same way, to compare with;
//! - tidy: sizes 1–2px apart made one, siblings spaced evenly, padding
//!   even above and below, near-misses put on their line;
//! - scale: tidy, then every gap on a small scale (4 8 12 16 24 32 48 64),
//!   the one most design systems use — few sizes, each clearly different;
//! - grouped: scale, and a group always further from its neighbours than
//!   its own parts are from each other (Gestalt proximity: what is near is
//!   read as together) — one step up the scale at least;
//! - golden: one base gap, and each level of grouping φ (1.618) times the
//!   one inside it — a modular scale;
//! - fibonacci: gaps from 3 5 8 13 21 34 55, each level of grouping the
//!   next number — ratios that tend to φ, in whole pixels;
//! - fourth, fifth: as golden, by the musical intervals Pythagoras heard
//!   in a string's lengths — 4:3 and 3:2 — gentler steps than φ.
//!
//! The score (0–100) counts what reads as untidy: many different gap sizes,
//! siblings unevenly spaced, a group no further from its neighbours than
//! its parts are from each other, padding uneven above and below, edges a
//! pixel or two off a shared line, gaps off a 4px grid, and a spacing scale
//! whose steps jump unevenly.

use crate::{Node, Rect, Report};
use image::RgbaImage;
use std::collections::HashMap;

pub struct Variant {
    pub name: &'static str,
    pub score: f32,
    pub notes: Vec<String>,
    pub image: RgbaImage,
}

const PHI: f32 = 1.618_034;
pub(crate) const SCALE: [f32; 10] = [4.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0, 96.0, 128.0];
const FIB: [f32; 9] = [2.0, 3.0, 5.0, 8.0, 13.0, 21.0, 34.0, 55.0, 89.0];
/// Gaps wider than this are the page's layout (a footer's distance), not its rhythm: left alone.
const RHYTHM: f32 = 64.0;

pub(crate) fn nearest(v: f32, steps: &[f32]) -> f32 {
    *steps.iter().min_by(|a, b| (*a - v).abs().partial_cmp(&(*b - v).abs()).unwrap()).unwrap()
}

fn step_up(v: f32, steps: &[f32]) -> f32 {
    *steps.iter().find(|s| **s > v * 1.4).unwrap_or(steps.last().unwrap())
}

/// How many levels of grouping a node holds: an element none.
fn height(nodes: &[Node], id: usize) -> u32 {
    nodes[id].children.iter().map(|c| 1 + height(nodes, *c)).max().unwrap_or(0)
}

/// The rhythm of a layout, as it stands: gaps between stacked things, by parent.
struct Gaps {
    /// (parent, index of the later child, size in CSS px)
    list: Vec<(usize, usize, f32)>,
}

fn gaps_of(nodes: &[Node], scale: f32) -> Gaps {
    let mut list = vec![];
    for n in nodes {
        if n.flow != Some("column") {
            continue;
        }
        for i in 1..n.children.len() {
            let (a, b) = (&nodes[n.children[i - 1]].rect, &nodes[n.children[i]].rect);
            list.push((n.id, i, b.y.saturating_sub(a.bottom()) as f32 / scale));
        }
    }
    Gaps { list }
}

/// A rule's answers: each column gap's new size, each surface's new room above and below.
pub(crate) struct Plan {
    /// Device pixels per CSS pixel, for the diagram's line widths.
    pub(crate) ink: f32,
    pub(crate) gap: HashMap<(usize, usize), f32>,
    pub(crate) pad: HashMap<usize, (f32, f32)>,
    pub(crate) shift: HashMap<usize, f32>,
    pub(crate) notes: Vec<String>,
}

pub(crate) fn plan(name: &str, nodes: &[Node], report: &Report) -> Plan {
    let s = report.scale;
    let gaps = gaps_of(nodes, s);
    let mut gap: HashMap<(usize, usize), f32> = gaps.list.iter().map(|(p, i, g)| ((*p, *i), *g)).collect();
    let mut pad: HashMap<usize, (f32, f32)> = HashMap::new();
    for n in nodes {
        if let (Some(p), true) = (n.padding, n.content.is_some()) {
            pad.insert(n.id, (p[0], p[2]));
        }
    }
    let mut shift = HashMap::new();
    let mut notes = vec![];
    if name == "original" {
        return Plan { ink: report.scale, gap, pad, shift, notes };
    }

    // Tidy: near sizes made one (the commonest of them), siblings evenly
    // spaced, padding even, near-misses on their line.
    let mut counts: HashMap<i32, usize> = HashMap::new();
    for g in gap.values() {
        *counts.entry(g.round() as i32).or_default() += 1;
    }
    let settle = |v: f32| -> f32 {
        if v > RHYTHM {
            return v;
        }
        let r = v.round() as i32;
        counts.iter().filter(|(k, _)| (**k - r).abs() <= 2).max_by_key(|(k, n)| (**n, -(*k - r).abs())).map(|(k, _)| *k as f32).unwrap_or(v)
    };
    let mut by_parent: HashMap<usize, Vec<(usize, f32)>> = HashMap::new();
    for ((p, i), g) in &gap {
        by_parent.entry(*p).or_default().push((*i, settle(*g)));
    }
    for (p, list) in &by_parent {
        let mut sizes: Vec<f32> = list.iter().map(|x| x.1).filter(|g| *g <= RHYTHM).collect();
        sizes.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let even = sizes.len() >= 2 && sizes[sizes.len() - 1] - sizes[0] <= 8.0;
        let median = sizes.get(sizes.len() / 2).copied();
        for (i, g) in list {
            let v = match (even, median) {
                (true, Some(m)) if *g <= RHYTHM => m,
                _ => *g,
            };
            gap.insert((*p, *i), v);
        }
    }
    for (_, (t, b)) in pad.iter_mut() {
        if (*t - *b).abs() <= 8.0 {
            let m = t.max(*b);
            *t = m;
            *b = m;
        }
    }
    for f in &report.findings {
        if (f.kind == "near-miss" || f.kind == "column-miss") && f.shift != 0.0 {
            shift.insert(f.nodes[0], f.shift);
        }
    }
    notes.push(format!("{} near sizes merged, siblings spaced evenly, padding evened, {} edges put on their line", counts.len(), shift.len()));
    if name == "tidy" {
        return Plan { ink: report.scale, gap, pad, shift, notes };
    }

    // The inner rhythm of each node: the widest gap inside it.
    fn inner(nodes: &[Node], id: usize, gap: &HashMap<(usize, usize), f32>) -> f32 {
        let own = (1..nodes[id].children.len()).filter_map(|i| gap.get(&(id, i))).cloned().fold(0.0, f32::max);
        nodes[id].children.iter().map(|c| inner(nodes, *c, gap)).fold(own, f32::max)
    }

    match name {
        "scale" | "grouped" => {
            for g in gap.values_mut() {
                if *g <= RHYTHM {
                    *g = nearest(*g, &SCALE);
                }
            }
            for (t, b) in pad.values_mut() {
                *t = nearest(*t, &SCALE);
                *b = nearest(*b, &SCALE);
            }
            notes.push("gaps and padding on 4 8 12 16 24 32 48 64".into());
            if name == "grouped" {
                let keys: Vec<(usize, usize)> = gap.keys().cloned().collect();
                let mut raised = 0;
                for (p, i) in keys {
                    let (a, b) = (nodes[p].children[i - 1], nodes[p].children[i]);
                    let within = inner(nodes, a, &gap).max(inner(nodes, b, &gap));
                    let g = gap[&(p, i)];
                    if within > 0.0 && g <= RHYTHM && g < within * 1.4 {
                        gap.insert((p, i), step_up(within, &SCALE));
                        raised += 1;
                    }
                }
                notes.push(format!("{raised} gaps between groups raised above the gaps inside them"));
            }
        }
        "golden" | "fibonacci" | "fourth" | "fifth" => {
            let ratio = match name { "fourth" => 4.0 / 3.0, "fifth" => 1.5, _ => PHI };
            // The base: the commonest small gap, and each level of grouping one step up.
            let base = counts.iter().filter(|(k, _)| **k >= 4 && **k <= 16).max_by_key(|(_, n)| **n).map(|(k, _)| *k as f32).unwrap_or(8.0);
            let keys: Vec<(usize, usize)> = gap.keys().cloned().collect();
            for (p, i) in keys {
                if gap[&(p, i)] > RHYTHM {
                    continue;
                }
                let (a, b) = (nodes[p].children[i - 1], nodes[p].children[i]);
                let level = height(nodes, a).max(height(nodes, b)).min(4) as i32;
                let v = if name != "fibonacci" {
                    (base * ratio.powi(level)).round()
                } else {
                    let at = FIB.iter().position(|f| *f >= base).unwrap_or(3);
                    FIB[(at + level as usize).min(FIB.len() - 1)]
                };
                gap.insert((p, i), v);
            }
            for (t, b) in pad.values_mut() {
                let v = if name != "fibonacci" { (base * ratio).round().max(t.min(*b)) } else { nearest(t.max(*b), &FIB) };
                // A field's room stays a field's: only evened, never inflated past it.
                let v = if t.max(*b) < base { nearest(t.max(*b), &FIB) } else { v.min(t.max(*b) * ratio) };
                *t = v;
                *b = v;
            }
            notes.push(if name != "fibonacci" { format!("base {base}px, each level ×{:.3}: {} {} {}", ratio, base, (base * ratio).round(), (base * ratio * ratio).round()) } else { format!("Fibonacci from {base}px up, a number per level of grouping") });
        }
        _ => {}
    }
    Plan { ink: report.scale, gap, pad, shift, notes }
}

/// Where everything goes, vertically: new top and height per node (device px).
fn place(nodes: &[Node], id: usize, y: f32, plan: &Plan, s: f32, top: &mut HashMap<usize, f32>, tall: &mut HashMap<usize, f32>) -> f32 {
    let n = &nodes[id];
    top.insert(id, y);
    if n.children.is_empty() {
        tall.insert(id, n.rect.h as f32);
        return n.rect.h as f32;
    }
    let (content_top, pad_t, pad_b) = match (n.content, plan.pad.get(&id)) {
        (Some(c), Some((t, b))) => {
            // The frame is part of the edge: padding was measured from the edge.
            (c.y, t * s, b * s)
        }
        _ => (n.rect.y, 0.0, 0.0),
    };
    let start = y + pad_t;
    let mut end = start;
    if n.flow == Some("column") {
        let mut pos = start;
        for (i, c) in n.children.iter().enumerate() {
            if i == 0 {
                pos += nodes[*c].rect.y.saturating_sub(content_top) as f32;
            } else {
                pos += plan.gap.get(&(id, i)).copied().unwrap_or(0.0) * s;
            }
            pos += place(nodes, *c, pos, plan, s, top, tall);
        }
        end = pos;
    } else {
        for c in &n.children {
            let off = nodes[*c].rect.y.saturating_sub(content_top) as f32;
            let h = place(nodes, *c, start + off, plan, s, top, tall);
            end = end.max(start + off + h);
        }
    }
    let h = if n.content.is_some() { end - y + pad_b } else { end - y };
    tall.insert(id, h);
    h
}

/// A rounded box, its edge smoothed: how much of pixel (x, y) it covers.
fn cover(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let r = r.min(w / 2.0).min(h / 2.0);
    let (cx, cy) = (x.clamp(r, w - r), y.clamp(r, h - r));
    let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
    (r - d + 0.5).clamp(0.0, 1.0)
}

pub(crate) fn fill(out: &mut RgbaImage, x0: i64, y0: i64, w: i64, h: i64, r: f32, c: [u8; 3]) {
    for j in 0..h {
        for i in 0..w {
            let (tx, ty) = (x0 + i, y0 + j);
            if tx < 0 || ty < 0 || tx as u32 >= out.width() || ty as u32 >= out.height() {
                continue;
            }
            let a = cover(i as f32 + 0.5, j as f32 + 0.5, w as f32, h as f32, r);
            if a <= 0.0 {
                continue;
            }
            let p = out.get_pixel_mut(tx as u32, ty as u32);
            for k in 0..3 {
                p.0[k] = (p.0[k] as f32 * (1.0 - a) + c[k] as f32 * a).round() as u8;
            }
        }
    }
}

/// The shapes, laid out again: each surface drawn anew from what was
/// measured of it (its colour, its border, its corners), each element its
/// own pixels, on a clean page — nothing of the old layout carried along.
fn draw(img: &RgbaImage, nodes: &[Node], id: usize, dx: f32, plan: &Plan, top: &HashMap<usize, f32>, tall: &HashMap<usize, f32>, out: &mut RgbaImage) {
    let n = &nodes[id];
    let dx = dx + plan.shift.get(&id).copied().unwrap_or(0.0);
    let (ny, nh) = (top[&id].round() as i64, tall[&id].round() as i64);
    let x0 = (n.rect.x as f32 + dx).round() as i64;
    let w = n.rect.w as i64;
    // A diagram, black on white: a surface its outline, an element a block.
    if n.kind == "surface" && n.parent.is_some() {
        let r = n.radius as f32;
        let t = (1.5 * plan.ink).round().max(1.0) as i64;
        fill(out, x0, ny, w, nh, r, [0, 0, 0]);
        fill(out, x0 + t, ny + t, w - 2 * t, nh - 2 * t, (r - t as f32).max(0.0), [255, 255, 255]);
    } else if n.kind == "element" {
        fill(out, x0, ny, w, nh, 2.0 * plan.ink, [0, 0, 0]);
    }
    for c in &n.children {
        draw(img, nodes, *c, dx, plan, top, tall, out);
    }
}

/**
 * How a layout reads, on the four things taste asks of it — each 0-100,
 * with why not 100:
 * - uncluttered: few edges to start from, nothing in the wrong column or a
 *   pixel off its line, not too many things for its room;
 * - balanced: its weight (dark ink) centred across, and each surface's room
 *   even above and below;
 * - equally spaced: few gap sizes, on a 4px grid, siblings spaced alike, a
 *   group further from its neighbours than its parts are from each other;
 * - harmonious: its spacing steps in a steady ratio, controls side by side
 *   one height, few corner radii.
 * Overall: their geometric mean — one poor quality is not made up by others.
 */
#[derive(Debug, Clone, serde::Serialize)]
pub struct Quality {
    pub uncluttered: f32,
    pub balanced: f32,
    pub spaced: f32,
    pub harmonious: f32,
    pub overall: f32,
    /// Why not 100: (which quality, what).
    pub why: Vec<(&'static str, String)>,
}

pub(crate) fn quality(nodes: &[Node], plan: &Plan, report: &Report) -> Quality {
    let s = report.scale;
    let (mut clutter, mut balance, mut spacing, mut harmony) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut why: Vec<(&'static str, String)> = vec![];

    // Equally spaced.
    let small: Vec<f32> = plan.gap.values().cloned().filter(|g| *g <= RHYTHM).collect();
    let mut distinct: Vec<i32> = small.iter().map(|g| g.round() as i32).collect();
    distinct.sort();
    distinct.dedup();
    if distinct.len() > 5 {
        spacing += 1.5 * (distinct.len() - 5) as f32;
        why.push(("spaced", format!("{} gap sizes", distinct.len())));
    }
    let off = small.iter().filter(|g| (g.round() as i32) % 4 != 0).count();
    spacing += 0.3 * off as f32;
    let mut by_parent: HashMap<usize, Vec<f32>> = HashMap::new();
    for ((p, _), g) in &plan.gap {
        if *g <= RHYTHM {
            by_parent.entry(*p).or_default().push(*g);
        }
    }
    let uneven = by_parent.values().filter(|l| l.len() >= 2 && {
        let (lo, hi) = l.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
        hi - lo > 0.5 && hi - lo <= 8.0
    }).count();
    spacing += 3.0 * uneven as f32;
    if uneven > 0 {
        why.push(("spaced", format!("{uneven} unevenly spaced sets")));
    }
    fn inner(nodes: &[Node], id: usize, gap: &HashMap<(usize, usize), f32>) -> f32 {
        let own = (1..nodes[id].children.len()).filter_map(|i| gap.get(&(id, i))).cloned().fold(0.0, f32::max);
        nodes[id].children.iter().map(|c| inner(nodes, *c, gap)).fold(own, f32::max)
    }
    let mut blurred = 0;
    for ((p, i), g) in &plan.gap {
        if *g > RHYTHM {
            continue;
        }
        let (a, b) = (nodes[*p].children[*i - 1], nodes[*p].children[*i]);
        let within = inner(nodes, a, &plan.gap).max(inner(nodes, b, &plan.gap));
        if within > 0.0 && *g <= within * 1.2 {
            blurred += 1;
        }
    }
    spacing += 4.0 * blurred as f32;
    if blurred > 0 {
        why.push(("spaced", format!("{blurred} groups not set apart")));
    }

    // Balanced.
    let lopsided = plan.pad.iter().filter(|(id, (t, b))| (t - b).abs() > 0.5 && nodes[**id].rect.h as f32 / s <= 120.0).count();
    balance += 2.0 * lopsided as f32;
    if lopsided > 0 {
        why.push(("balanced", format!("{lopsided} surfaces uneven above and below")));
    }
    // Its weight across: a form may run down the page, not lean to a side.
    // Text reads from the left, so a form leans left a little by nature: only a clear lean counts.
    let lean = report.weight[0].abs();
    if lean > 0.08 {
        balance += 60.0 * (lean - 0.08);
        why.push(("balanced", format!("its weight leans {} by {:.0}% of its width", if report.weight[0] < 0.0 { "left" } else { "right" }, lean * 100.0)));
    }

    // Uncluttered.
    let astray = report.findings.iter().filter(|f| f.kind == "column-miss" && !plan.shift.contains_key(&f.nodes[0])).count();
    clutter += 6.0 * astray as f32;
    if astray > 0 {
        why.push(("uncluttered", format!("{astray} set in the wrong column")));
    }
    let misses = report.findings.iter().filter(|f| f.kind == "near-miss" && !plan.shift.contains_key(&f.nodes[0])).count();
    clutter += 2.0 * misses as f32;
    if misses > 0 {
        why.push(("uncluttered", format!("{misses} edges just off their line")));
    }
    // Edges things start from: each a line the eye has to follow.
    // Boxes only: text starts where its first letter's ink does, a pixel or two either way.
    let placed: Vec<&Node> = nodes.iter().filter(|n| n.kind == "surface" && n.parent.is_some()).collect();
    let mut lefts: Vec<i32> = placed.iter().map(|n| ((n.rect.x as f32 + plan.shift.get(&n.id).copied().unwrap_or(0.0)) / s / 2.0).round() as i32).collect();
    lefts.sort();
    lefts.dedup();
    if lefts.len() > 4 {
        clutter += 1.5 * (lefts.len() - 4) as f32;
        why.push(("uncluttered", format!("{} different left edges", lefts.len())));
    }
    // Things for its room: more than one element to every 60×60 is crowded.
    let area = report.width * report.height / 3600.0;
    let elements = nodes.iter().filter(|n| n.kind == "element").count() as f32;
    if elements > area {
        clutter += 2.0 * (elements - area);
        why.push(("uncluttered", format!("{elements} things in room for {area:.0}")));
    }

    // Harmonious.
    let steps: Vec<f32> = distinct.iter().map(|v| *v as f32).filter(|v| *v >= 4.0).collect();
    for w in steps.windows(2) {
        harmony += 1.0 * (w[1] / w[0] / 1.5).ln().abs();
    }
    // Controls one beside another, nearly (not quite) one height.
    let heights: Vec<(f32, usize)> = nodes.iter().filter(|n| n.kind == "surface" && n.parent.is_some() && n.rect.h as f32 / s <= 64.0).map(|n| (n.rect.h as f32 / s, n.id)).collect();
    let kinds = crate::clusters(&heights, 0.6);
    let near_heights = kinds.windows(2).filter(|w| (w[1].0 - w[0].0) <= 4.0).count();
    if near_heights > 0 {
        harmony += 3.0 * near_heights as f32;
        why.push(("harmonious", format!("{near_heights} control heights a few pixels apart")));
    }
    let mut radii: Vec<u32> = nodes.iter().filter(|n| n.kind == "surface" && n.parent.is_some() && n.radius > 0).map(|n| (n.radius as f32 / s).round() as u32).collect();
    radii.sort();
    radii.dedup();
    if radii.len() > 3 {
        harmony += 2.0 * (radii.len() - 3) as f32;
        why.push(("harmonious", format!("{} corner radii", radii.len())));
    }

    let of = |u: f32| (100.0 * (-u / 20.0).exp() * 10.0).round() / 10.0;
    let (uncluttered, balanced, spaced, harmonious) = (of(clutter), of(balance), of(spacing), of(harmony));
    let overall = ((uncluttered.max(1.0) * balanced.max(1.0) * spaced.max(1.0) * harmonious.max(1.0)).powf(0.25) * 10.0).round() / 10.0;
    Quality { uncluttered, balanced, spaced, harmonious, overall, why }
}

/// What reads as untidy, counted: the four qualities' overall, and why.
pub(crate) fn score_gaps(nodes: &[Node], plan: &Plan, report: &Report) -> (f32, Vec<String>) {
    let q = quality(nodes, plan, report);
    (q.overall, q.why.into_iter().map(|(_, w)| w).collect())
}

/// The screenshot as it is, on the four qualities.
pub fn quality_as_is(report: &Report) -> Quality {
    quality(&report.nodes, &plan("original", &report.nodes, report), report)
}

/// The screenshot as it is, scored: 0-100, and why not 100.
pub fn score_as_is(report: &Report) -> (f32, Vec<String>) {
    let q = quality_as_is(report);
    (q.overall, q.why.into_iter().map(|(_, w)| w).collect())
}

pub fn relayouts(img: &RgbaImage, report: &Report) -> Vec<Variant> {
    let nodes = &report.nodes;
    let root = 0;
    let mut out = vec![];
    for name in ["original", "tidy", "scale", "grouped", "golden", "fibonacci", "fourth", "fifth"] {
        let plan = plan(name, nodes, report);
        let (mut top, mut tall) = (HashMap::new(), HashMap::new());
        let h = place(nodes, root, 0.0, &plan, report.scale, &mut top, &mut tall);
        let mut image = RgbaImage::from_pixel(img.width(), h.round().max(1.0) as u32, image::Rgba([255, 255, 255, 255]));
        draw(img, nodes, root, 0.0, &plan, &top, &tall, &mut image);
        let (score, why) = score_gaps(nodes, &plan, report);
        let mut notes = plan.notes.clone();
        notes.extend(why);
        out.push(Variant { name, score: (score * 10.0).round() / 10.0, notes, image });
    }
    out.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap());
    let _ = Rect { x: 0, y: 0, w: 0, h: 0 };
    out
}
