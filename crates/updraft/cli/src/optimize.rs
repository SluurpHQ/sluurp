//! `--optimize` and `--minify`: Lightning CSS as @tailwindcss/node runs it.

/// Optimizes and minifies as Tailwind's CLI does for `--optimize` and `--minify` (`optimize()` of @tailwindcss/node):
/// Lightning CSS twice, with its browser targets, then `@media not (` written as `@media not all and (`.
///
/// A source map is carried through, as @tailwindcss/node does with `map`: each pass maps its output onto its input
/// and extends the map it was given. `file` is the name the input goes by in the map.
pub fn optimize_with_map(
    css: &str,
    minify: bool,
    file: &str,
    map: Option<&str>,
) -> (String, Option<String>) {
    use lightningcss::stylesheet::{
        MinifyOptions, ParserFlags, ParserOptions, PrinterOptions, StyleSheet,
    };
    use lightningcss::targets::{Browsers, Features, Targets};
    use parcel_sourcemap::SourceMap;
    fn pass(
        code: &str,
        minify: bool,
        file: &str,
        map: Option<&str>,
    ) -> Option<(String, Option<String>)> {
        let mut source_map = map.map(|_| {
            let mut sm = SourceMap::new("/");
            sm.add_source(file);
            let _ = sm.set_source_content(0, code);
            sm
        });
        let options = ParserOptions {
            filename: file.into(),
            flags: ParserFlags::CUSTOM_MEDIA | ParserFlags::DEEP_SELECTOR_COMBINATOR,
            error_recovery: true,
            ..ParserOptions::default()
        };
        let mut sheet = StyleSheet::parse(code, options).ok()?;
        let targets = Targets {
            browsers: Some(Browsers {
                safari: Some((16 << 16) | (4 << 8)),
                ios_saf: Some((16 << 16) | (4 << 8)),
                firefox: Some(128 << 16),
                chrome: Some(111 << 16),
                ..Browsers::default()
            }),
            include: Features::Nesting | Features::MediaQueries,
            exclude: Features::LogicalProperties | Features::DirSelector | Features::LightDark,
        };
        sheet
            .minify(MinifyOptions {
                targets,
                ..MinifyOptions::default()
            })
            .ok()?;
        let code = sheet
            .to_css(PrinterOptions {
                minify,
                targets,
                source_map: source_map.as_mut(),
                ..PrinterOptions::default()
            })
            .ok()?
            .code;
        let map = match (source_map, map) {
            (Some(mut sm), Some(input)) => {
                if let Ok(mut given) = SourceMap::from_json("/", input) {
                    let _ = sm.extends(&mut given);
                }
                sm.to_json(None).ok()
            }
            _ => None,
        };
        Some((code, map))
    }
    let Some((once, map1)) = pass(css, minify, file, map) else {
        return (css.to_string(), map.map(str::to_string));
    };
    let Some((twice, map2)) = pass(&once, minify, file, map1.as_deref()) else {
        return (once, map1);
    };
    match map2 {
        Some(m) => {
            let (code, map) = updraft::tw::sourcemap::replace_media_not(&twice, &m);
            (code, Some(map))
        }
        None => (twice.replace("@media not (", "@media not all and ("), None),
    }
}
