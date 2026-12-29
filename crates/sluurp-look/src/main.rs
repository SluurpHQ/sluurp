//! `sluurp-look shot.png [--scale 2] [--json] [--overlay out.png]`

use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut file, mut scale, mut json, mut overlay, mut relayout, mut scored) = (None, 1.0f32, false, None, None::<String>, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--scale" => scale = args.next().and_then(|s| s.parse().ok()).unwrap_or(1.0),
            "--json" => json = true,
            "--score" => scored = true,
            "--overlay" => overlay = args.next(),
            "--relayout" => relayout = args.next(),
            "-h" | "--help" => {
                println!("sluurp-look SHOT.png [--scale 2] [--json] [--overlay OUT.png] [--relayout OUT.png]\n\nMeasures a screenshot's layout: surfaces and their padding, gaps, shared edges,\nthe spacing used, and what is nearly (not quite) in line or in step.\n--scale: device pixels per CSS pixel (2 for a Retina screenshot).\n--relayout: the screen's shapes laid out again, settled by forces (springs to a\n4px scale, groups set apart, magnets to shared edges and the grid), as a\nblack-and-white diagram (OUT.png) and its settling (OUT.gif), scored before and after.");
                return;
            }
            _ => file = Some(a),
        }
    }
    let Some(file) = file else {
        eprintln!("sluurp-look: which screenshot? (--help)");
        std::process::exit(2);
    };
    let img = match image::open(&file) {
        Ok(i) => i.to_rgba8(),
        Err(e) => {
            eprintln!("sluurp-look: {file}: {e}");
            std::process::exit(1);
        }
    };
    let started = Instant::now();
    let report = sluurp_look::look(&img, scale);
    let took = started.elapsed();
    if json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else {
        print!("{}", sluurp_look::summary(&report));
        eprintln!("({} ms)", took.as_millis());
    }
    if scored {
        let q = sluurp_look::relayout::quality_as_is(&report);
        println!("score: {:.1}  uncluttered {:.1} · balanced {:.1} · equally spaced {:.1} · harmonious {:.1}", q.overall, q.uncluttered, q.balanced, q.spaced, q.harmonious);
        for (what, why) in &q.why {
            println!("  {what}: {why}");
        }
    }
    if let Some(out) = relayout {
        // One relayout, settled; its picture, and how it settled, step by step.
        let stem = out.trim_end_matches(".png").to_string();
        let done = sluurp_look::settle::settle(&img, &report, 6);
        if let Err(e) = done.image.save(format!("{stem}.png")) {
            eprintln!("sluurp-look: {stem}.png: {e}");
        }
        match std::fs::File::create(format!("{stem}.gif")) {
            Ok(file) => {
                let mut gif = image::codecs::gif::GifEncoder::new_with_speed(file, 10);
                let _ = gif.set_repeat(image::codecs::gif::Repeat::Infinite);
                for f in done.frames {
                    let frame = image::Frame::from_parts(f, 0, 0, image::Delay::from_numer_denom_ms(60, 1));
                    let _ = gif.encode_frame(frame);
                }
            }
            Err(e) => eprintln!("sluurp-look: {stem}.gif: {e}"),
        }
        println!("relayout: {:.1} → {:.1}  {}", done.score_before, done.score, done.notes.join("; "));
    }
    if let Some(out) = overlay {
        if let Err(e) = sluurp_look::overlay(&img, &report).save(&out) {
            eprintln!("sluurp-look: {out}: {e}");
            std::process::exit(1);
        }
    }
}
