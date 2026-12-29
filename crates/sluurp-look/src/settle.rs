//! The relayout, settled: a force-directed relaxation to equilibrium. Every
//! block pulls on its neighbours and pushes them off, edges near a line are
//! drawn onto it, and the whole is shaken, less and less, until nothing moves.
//!
//! - Springs: two neighbours (side by side, or one above the other) want
//!   the gap the rule gives them — a step on the 4px scale, and a group
//!   further from its neighbours than its own parts are from each other.
//!   Further apart, they attract; closer, they repel.
//! - Magnets: edges within a few pixels of each other (left, right, centre;
//!   tops of things side by side) are drawn together, and hold.
//! - Bodies: blocks never overlap; pushed apart where they would.
//! - Damping: every step keeps only part of the speed, as in a thick
//!   medium, so they drift, not bounce; and annealing: a little noise,
//!   cooling to none, lets them leave a tangle before they settle.
//!
//! - The grid: interfaces set things on columns nobody drew — the left
//!   edges several things share. Each is a line on the page that draws a
//!   block's left edge onto it when it is near.
//!
//! Each container settles its own children, all at once, step by step; a
//! surface's size follows what it holds (its padding the rule's), so a
//! change deep inside moves everything after it.

use crate::relayout::{fill, plan, score_gaps, Plan};
use crate::{Node, Report};
use image::RgbaImage;
use std::collections::HashMap;

pub struct Settled {
    pub score_before: f32,
    pub score: f32,
    pub notes: Vec<String>,
    pub image: RgbaImage,
    pub frames: Vec<RgbaImage>,
}

#[derive(Clone, Copy)]
struct Body {
    /// Its top-left, in its container's content box (device px).
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    w: f32,
    h: f32,
}

enum Tie {
    /// A spring between two neighbours: horizontal (side by side) or vertical, and its rest length.
    Spring { a: usize, b: usize, across: bool, rest: f32 },
    /// A magnet between two edges: 0 left, 1 right, 2 centre-x, 3 top.
    Magnet { a: usize, b: usize, edge: u8 },
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % 10_000) as f32 / 5_000.0 - 1.0
    }
}

fn overlap(a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    a1.min(b1) - a0.max(b0)
}

pub fn settle(img: &RgbaImage, report: &Report, frames_every: usize) -> Settled {
    let nodes = &report.nodes;
    let s = report.scale;
    let rule = plan("grouped", nodes, report);
    let before = score_gaps(nodes, &plan("original", nodes, report), report).0;

    // Containers, children before parents.
    let mut order = vec![];
    fn post(nodes: &[Node], id: usize, out: &mut Vec<usize>) {
        for c in &nodes[id].children {
            post(nodes, *c, out);
        }
        if !nodes[id].children.is_empty() {
            out.push(id);
        }
    }
    post(nodes, 0, &mut order);

    // Each node's content origin, as it was: a surface's content box, else its own box.
    let origin = |n: &Node| n.content.map(|c| (c.x as f32, c.y as f32)).unwrap_or((n.rect.x as f32, n.rect.y as f32));
    let mut body: Vec<Body> = nodes.iter().map(|n| Body { x: 0.0, y: 0.0, vx: 0.0, vy: 0.0, w: n.rect.w as f32, h: n.rect.h as f32 }).collect();
    for n in nodes {
        let (ox, oy) = origin(n);
        for c in &n.children {
            let r = nodes[*c].rect;
            body[*c].x = r.x as f32 - ox;
            body[*c].y = r.y as f32 - oy;
        }
    }
    // A surface's padding: the rule's above and below, its own at the sides.
    let pads: HashMap<usize, [f32; 4]> = nodes
        .iter()
        .filter_map(|n| {
            let p = n.padding?;
            n.content?;
            let (t, b) = rule.pad.get(&n.id).copied().unwrap_or((p[0], p[2]));
            Some((n.id, [t * s, p[1] * s, b * s, p[3] * s]))
        })
        .collect();

    // The ties, from the layout as it was.
    let mut ties: HashMap<usize, Vec<Tie>> = HashMap::new();
    let near = 8.0 * s;
    for &p in &order {
        let kids = &nodes[p].children;
        let mut list = vec![];
        for (ia, &a) in kids.iter().enumerate() {
            for (ib, &b) in kids.iter().enumerate().skip(ia + 1) {
                let (ra, rb) = (nodes[a].rect, nodes[b].rect);
                let (ax0, ax1, ay0, ay1) = (ra.x as f32, ra.right() as f32, ra.y as f32, ra.bottom() as f32);
                let (bx0, bx1, by0, by1) = (rb.x as f32, rb.right() as f32, rb.y as f32, rb.bottom() as f32);
                let side = overlap(ay0, ay1, by0, by1) > 0.0;
                let stacked = overlap(ax0, ax1, bx0, bx1) > 0.0;
                // Neighbours only: nothing of theirs between them.
                let between = |k: usize| {
                    let rk = nodes[k].rect;
                    let (kx0, kx1, ky0, ky1) = (rk.x as f32, rk.right() as f32, rk.y as f32, rk.bottom() as f32);
                    if side {
                        overlap(ay0, ay1, ky0, ky1) > 0.0 && kx0 >= ax1.min(bx1) && kx1 <= ax0.max(bx0)
                    } else {
                        overlap(ax0, ax1, kx0, kx1) > 0.0 && ky0 >= ay1.min(by1) && ky1 <= ay0.max(by0)
                    }
                };
                let clear = !kids.iter().any(|&k| k != a && k != b && between(k));
                if side && clear {
                    let (l, r) = if ax0 <= bx0 { (a, b) } else { (b, a) };
                    let gap = (nodes[r].rect.x as f32 - nodes[l].rect.right() as f32) / s;
                    let rest = if gap > 64.0 { gap } else { crate::relayout::nearest(gap, &crate::relayout::SCALE) };
                    list.push(Tie::Spring { a: l, b: r, across: true, rest: rest * s });
                } else if stacked && clear {
                    let (u, d) = if ay0 <= by0 { (a, b) } else { (b, a) };
                    let gap = (nodes[d].rect.y as f32 - nodes[u].rect.bottom() as f32) / s;
                    // The rule's gap, where it gave one (consecutive in a column).
                    let i = kids.iter().position(|&k| k == d).unwrap();
                    let rest = if i > 0 && kids[i - 1] == u { rule.gap.get(&(p, i)).copied() } else { None }
                        .unwrap_or(if gap > 64.0 { gap } else { crate::relayout::nearest(gap, &crate::relayout::SCALE) });
                    list.push(Tie::Spring { a: u, b: d, across: false, rest: rest * s });
                }
                // Magnets: edges already close, drawn (and held) together.
                if !side {
                    if (ax0 - bx0).abs() <= near { list.push(Tie::Magnet { a, b, edge: 0 }); }
                    if (ax1 - bx1).abs() <= near { list.push(Tie::Magnet { a, b, edge: 1 }); }
                    if ((ax0 + ax1) - (bx0 + bx1)).abs() / 2.0 <= near / 2.0 { list.push(Tie::Magnet { a, b, edge: 2 }); }
                } else if (ay0 - by0).abs() <= near / 2.0 {
                    list.push(Tie::Magnet { a, b, edge: 3 });
                }
            }
        }
        ties.insert(p, list);
    }

    // A container's size, from what it holds now.
    let size_of = |id: usize, body: &Vec<Body>| -> (f32, f32) {
        let n = &nodes[id];
        let (mut x1, mut y1) = (0.0f32, 0.0f32);
        for c in &n.children {
            x1 = x1.max(body[*c].x + body[*c].w);
            y1 = y1.max(body[*c].y + body[*c].h);
        }
        match pads.get(&id) {
            Some(p) => ((p[3] + x1 + p[1]).max(n.rect.w as f32), p[0] + y1 + p[2]),
            None => (x1.max(n.rect.w as f32), y1),
        }
    };

    // The imaginary grid: the left edges three or more things share, on the page.
    let grid: Vec<f32> = report.lines.iter().filter(|l| l.edge == "left" && l.nodes.len() >= 3).map(|l| l.at * s).collect();
    // Where each container's content starts on the page, as it was (it moves little sideways).
    let page_x: Vec<f32> = nodes.iter().map(|n| origin(n).0).collect();

    // Where each started: a memory of the layout, held weakly (firmly sideways).
    // What sits in the wrong column starts in the right one (a relayout's lesson).
    for f in &report.findings {
        if f.kind == "column-miss" {
            body[f.nodes[0]].x += f.shift;
        }
    }
    let home: Vec<(f32, f32)> = body.iter().map(|b| (b.x, b.y)).collect();

    let steps = 360;
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut frames = vec![];
    for step in 0..=steps {
        let heat = (1.0 - step as f32 / steps as f32).powi(2);
        for &p in &order {
            let kids = nodes[p].children.clone();
            let mut force: HashMap<usize, (f32, f32)> = kids.iter().map(|k| (*k, (0.0, 0.0))).collect();
            for tie in &ties[&p] {
                match *tie {
                    Tie::Spring { a, b, across, rest } => {
                        let (ba, bb) = (body[a], body[b]);
                        let gap = if across { bb.x - (ba.x + ba.w) } else { bb.y - (ba.y + ba.h) };
                        // As a layout reads, the first holds and the next moves to it.
                        let pull = 0.3 * (gap - rest);
                        let (fa, fb) = if across { ((0.0, 0.0), (-pull, 0.0)) } else { ((0.0, 0.0), (0.0, -pull)) };
                        let e = force.get_mut(&a).unwrap();
                        *e = (e.0 + fa.0, e.1 + fa.1);
                        let e = force.get_mut(&b).unwrap();
                        *e = (e.0 + fb.0, e.1 + fb.1);
                    }
                    Tie::Magnet { a, b, edge } => {
                        let (ba, bb) = (body[a], body[b]);
                        let d = match edge {
                            0 => bb.x - ba.x,
                            1 => (bb.x + bb.w) - (ba.x + ba.w),
                            2 => (bb.x + bb.w / 2.0) - (ba.x + ba.w / 2.0),
                            _ => bb.y - ba.y,
                        };
                        if d.abs() > near * 1.5 {
                            continue;
                        }
                        let pull = 0.3 * d;
                        let (fa, fb) = if edge == 3 { ((0.0, pull), (0.0, -pull)) } else { ((pull, 0.0), (-pull, 0.0)) };
                        let e = force.get_mut(&a).unwrap();
                        *e = (e.0 + fa.0, e.1 + fa.1);
                        let e = force.get_mut(&b).unwrap();
                        *e = (e.0 + fb.0, e.1 + fb.1);
                    }
                }
            }
            // Memory: each block is held, weakly, near where it was.
            for &k in &kids {
                let e = force.get_mut(&k).unwrap();
                e.0 += 0.12 * (home[k].0 - body[k].x);
                e.1 += 0.01 * (home[k].1 - body[k].y);
            }
            // The grid draws near left edges onto its columns.
            for &k in &kids {
                let x = page_x[p] + body[k].x;
                if let Some(g) = grid.iter().map(|g| g - x).filter(|d| d.abs() <= near && d.abs() > 0.01).min_by(|a, b| a.abs().partial_cmp(&b.abs()).unwrap()) {
                    let e = force.get_mut(&k).unwrap();
                    e.0 += 0.2 * g;
                }
            }
            // Bodies: never through each other.
            for (i, &a) in kids.iter().enumerate() {
                for &b in &kids[i + 1..] {
                    let (ba, bb) = (body[a], body[b]);
                    let ox = overlap(ba.x, ba.x + ba.w, bb.x, bb.x + bb.w);
                    let oy = overlap(ba.y, ba.y + ba.h, bb.y, bb.y + bb.h);
                    if ox > 0.0 && oy > 0.0 {
                        let push = 0.5 * ox.min(oy);
                        let (dx, dy) = if ox < oy { (if ba.x < bb.x { -push } else { push }, 0.0) } else { (0.0, if ba.y < bb.y { -push } else { push }) };
                        let e = force.get_mut(&a).unwrap();
                        *e = (e.0 + dx, e.1 + dy);
                        let e = force.get_mut(&b).unwrap();
                        *e = (e.0 - dx, e.1 - dy);
                    }
                }
            }
            for &k in &kids {
                let (fx, fy) = force[&k];
                let b = &mut body[k];
                b.vx = (b.vx + fx + rng.next() * heat * 0.4 * s) * 0.72;
                b.vy = (b.vy + fy + rng.next() * heat * 0.4 * s) * 0.72;
                b.x += b.vx;
                b.y += b.vy;
            }
            // The content box starts where its first thing does, above; sideways
            // it stays where it was, so rows keep their shared columns.
            let my = kids.iter().fold(f32::MAX, |c, k| c.min(body[*k].y));
            for &k in &kids {
                body[k].y -= my;
            }
            let (w, h) = size_of(p, &body);
            body[p].w = w;
            body[p].h = h;
        }
        if frames_every > 0 && step % frames_every == 0 {
            frames.push(render(nodes, &body, &pads, s, false));
        }
    }
    // Settled: onto whole pixels.
    for b in body.iter_mut() {
        b.x = b.x.round();
        b.y = b.y.round();
    }
    for &p in &order {
        let (w, h) = size_of(p, &body);
        body[p].w = w;
        body[p].h = h;
    }
    let image = render(nodes, &body, &pads, s, true);
    if frames_every > 0 {
        for _ in 0..8 {
            frames.push(image.clone());
        }
    }

    // Scored as the relayouts are: the gaps it settled on.
    let mut gap = HashMap::new();
    for n in nodes {
        if n.flow != Some("column") {
            continue;
        }
        for i in 1..n.children.len() {
            let (a, b) = (body[n.children[i - 1]], body[n.children[i]]);
            gap.insert((n.id, i), ((b.y - (a.y + a.h)) / s).max(0.0).round());
        }
    }
    let pad: HashMap<usize, (f32, f32)> = pads.iter().map(|(id, p)| (*id, ((p[0] / s).round(), (p[2] / s).round()))).collect();
    let shift: HashMap<usize, f32> = report.findings.iter().filter(|f| f.kind == "near-miss" || f.kind == "column-miss").map(|f| (f.nodes[0], f.shift)).collect();
    let settled = Plan { ink: s, gap, pad, shift, notes: vec![] };
    let (score, why) = score_gaps(nodes, &settled, report);
    let mut notes = rule.notes.clone();
    notes.extend(why);
    let _ = img;
    Settled { score_before: before, score, notes, image, frames }
}

fn render(nodes: &[Node], body: &[Body], pads: &HashMap<usize, [f32; 4]>, s: f32, _last: bool) -> RgbaImage {
    // Where each thing is on the page: its container's place, padding, and its own.
    let mut at = vec![(0.0f32, 0.0f32); nodes.len()];
    fn place(nodes: &[Node], body: &[Body], pads: &HashMap<usize, [f32; 4]>, id: usize, x: f32, y: f32, at: &mut Vec<(f32, f32)>) {
        at[id] = (x, y);
        let (px, py) = pads.get(&id).map(|p| (p[3], p[0])).unwrap_or((0.0, 0.0));
        for c in &nodes[id].children {
            place(nodes, body, pads, *c, x + px + body[*c].x, y + py + body[*c].y, at);
        }
    }
    let root = &nodes[0];
    let (rx, ry) = pads.get(&0).map(|p| (p[3], p[0])).unwrap_or((0.0, 0.0));
    place(nodes, body, pads, 0, 0.0, 0.0, &mut at);
    let _ = (rx, ry);
    let (w, h) = (body[0].w.max(root.rect.w as f32), body[0].h.max(1.0));
    let mut out = RgbaImage::from_pixel(w.ceil() as u32, h.ceil() as u32, image::Rgba([255, 255, 255, 255]));
    for n in nodes {
        let (x, y) = at[n.id];
        let (bw, bh) = (body[n.id].w, body[n.id].h);
        let (x0, y0, w, h) = (x.round() as i64, y.round() as i64, bw.round() as i64, bh.round() as i64);
        if n.kind == "surface" && n.parent.is_some() {
            let t = (1.5 * s).round().max(1.0) as i64;
            let r = n.radius as f32;
            fill(&mut out, x0, y0, w, h, r, [0, 0, 0]);
            fill(&mut out, x0 + t, y0 + t, w - 2 * t, h - 2 * t, (r - t as f32).max(0.0), [255, 255, 255]);
        }
    }
    // Elements over surfaces, in order drawn inside-out.
    for n in nodes {
        if n.kind == "element" {
            let (x, y) = at[n.id];
            fill(&mut out, x.round() as i64, y.round() as i64, body[n.id].w as i64, body[n.id].h as i64, 2.0 * s, [0, 0, 0]);
        }
    }
    out
}
