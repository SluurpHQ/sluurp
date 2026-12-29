//! `@tailwindcss/aspect-ratio` 0.4.2.

use super::{call, o, plugin as make, s};
use crate::tw::js::{J, arg, native};

fn child_styles() -> J {
    o(vec![
        ("position", s("absolute")),
        ("height", s("100%")),
        ("width", s("100%")),
        ("top", s("0")),
        ("right", s("0")),
        ("bottom", s("0")),
        ("left", s("0")),
    ])
}

pub fn plugin() -> J {
    let values: Vec<(String, J)> = (1..=16)
        .map(|i| (i.to_string(), s(&i.to_string())))
        .collect();
    let mut theme = crate::tw::js::JObj::new();
    for (k, v) in values {
        theme.set(&k, v);
    }
    make(
        |api| {
            let values = call(api, "theme", &[s("aspectRatio")])?;
            let w = native(|_, args| {
                let value = arg(args, 0);
                Ok(J::Arr(vec![
                    o(vec![
                        ("position", s("relative")),
                        (
                            "paddingBottom",
                            s("calc(var(--tw-aspect-h) / var(--tw-aspect-w) * 100%)"),
                        ),
                        ("--tw-aspect-w", value),
                    ]),
                    o(vec![("> *", child_styles())]),
                ]))
            });
            let h = native(|_, args| Ok(o(vec![("--tw-aspect-h", arg(args, 0))])));
            call(
                api,
                "matchComponents",
                &[
                    o(vec![("aspect-w", w), ("aspect-h", h)]),
                    o(vec![("values", values)]),
                ],
            )?;
            call(
                api,
                "addComponents",
                &[o(vec![
                    (
                        ".aspect-none",
                        o(vec![("position", s("static")), ("paddingBottom", s("0"))]),
                    ),
                    (
                        ".aspect-none > *",
                        o(vec![
                            ("position", s("static")),
                            ("height", s("auto")),
                            ("width", s("auto")),
                            ("top", s("auto")),
                            ("right", s("auto")),
                            ("bottom", s("auto")),
                            ("left", s("auto")),
                        ]),
                    ),
                ])],
            )?;
            Ok(())
        },
        o(vec![
            ("theme", o(vec![("aspectRatio", J::Obj(theme))])),
            (
                "variants",
                o(vec![("aspectRatio", J::Arr(vec![s("responsive")]))]),
            ),
        ]),
    )
}
