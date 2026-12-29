//! `@tailwindcss/forms` 0.5.10.

use super::svg::svg_to_data_uri;
use super::{call, o, s, with_options};
use crate::tw::colors::colors;
use crate::tw::default_theme::default_theme;
use crate::tw::js::{J, JObj};

fn resolve_color(color: &J, opacity: &str) -> J {
    J::Str(
        color
            .to_js_string()
            .replacen("<alpha-value>", &format!("var({opacity}, 1)"), 1),
    )
}

fn handler(api: &J, options: &J) -> Result<(), String> {
    let theme = |path: &str, fallback: J| call(api, "theme", &[s(path), fallback]);
    let resolve_chevron_color = |path: &str, fallback: J| -> Result<J, String> {
        let resolved = theme(path, J::Undefined)?;
        if !resolved.truthy() || resolved.to_js_string().contains("var(") {
            return Ok(fallback);
        }
        Ok(J::Str(resolved.to_js_string().replacen(
            "<alpha-value>",
            "1",
            1,
        )))
    };
    let dt = default_theme();
    let base_font = dt.get("fontSize").get("base");
    let (base_font_size, base_line_height) =
        (base_font.get("0"), base_font.get("1").get("lineHeight"));
    let spacing = dt.get("spacing");
    let sp = |k: &str| spacing.get(k);
    let border_width = dt.get("borderWidth").get("DEFAULT");
    let radius_none = dt.get("borderRadius").get("none");
    let c = colors();
    let gray500 = c.get("gray").get("500");
    let blue600 = c.get("blue").get("600");

    let strategy: Vec<String> = match options.get("strategy") {
        J::Undefined => vec!["base".into(), "class".into()],
        v => vec![v.to_js_string()],
    };
    let gray = theme("colors.gray.500", gray500.clone())?;
    let blue = theme("colors.blue.600", blue600.clone())?;
    let url = |svg: String| s(&format!("url(\"{}\")", svg_to_data_uri(&svg)));
    let forced = || o(vec![("appearance", s("auto"))]);
    let chevron = resolve_chevron_color("colors.gray.500", gray500.clone())?.to_js_string();

    // Each rule: its selectors, those it has under the class strategy when they differ, and its declarations.
    type FormRule<'a> = (Vec<&'a str>, Option<Vec<&'a str>>, J);
    let rules: Vec<FormRule> = vec![
        (
            vec![
                "[type='text']",
                "input:where(:not([type]))",
                "[type='email']",
                "[type='url']",
                "[type='password']",
                "[type='number']",
                "[type='date']",
                "[type='datetime-local']",
                "[type='month']",
                "[type='search']",
                "[type='tel']",
                "[type='time']",
                "[type='week']",
                "[multiple]",
                "textarea",
                "select",
            ],
            Some(vec![".form-input", ".form-textarea", ".form-select", ".form-multiselect"]),
            o(vec![
                ("appearance", s("none")),
                ("background-color", s("#fff")),
                ("border-color", resolve_color(&gray, "--tw-border-opacity")),
                ("border-width", border_width.clone()),
                ("border-radius", radius_none.clone()),
                ("padding-top", sp("2")),
                ("padding-right", sp("3")),
                ("padding-bottom", sp("2")),
                ("padding-left", sp("3")),
                ("font-size", base_font_size),
                ("line-height", base_line_height),
                ("--tw-shadow", s("0 0 #0000")),
                (
                    "&:focus",
                    o(vec![
                        ("outline", s("2px solid transparent")),
                        ("outline-offset", s("2px")),
                        ("--tw-ring-inset", s("var(--tw-empty,/*!*/ /*!*/)")),
                        ("--tw-ring-offset-width", s("0px")),
                        ("--tw-ring-offset-color", s("#fff")),
                        ("--tw-ring-color", resolve_color(&blue, "--tw-ring-opacity")),
                        ("--tw-ring-offset-shadow", s("var(--tw-ring-inset) 0 0 0 var(--tw-ring-offset-width) var(--tw-ring-offset-color)")),
                        ("--tw-ring-shadow", s("var(--tw-ring-inset) 0 0 0 calc(1px + var(--tw-ring-offset-width)) var(--tw-ring-color)")),
                        ("box-shadow", s("var(--tw-ring-offset-shadow), var(--tw-ring-shadow), var(--tw-shadow)")),
                        ("border-color", resolve_color(&blue, "--tw-border-opacity")),
                    ]),
                ),
            ]),
        ),
        (
            vec!["input::placeholder", "textarea::placeholder"],
            Some(vec![".form-input::placeholder", ".form-textarea::placeholder"]),
            o(vec![("color", resolve_color(&gray, "--tw-text-opacity")), ("opacity", s("1"))]),
        ),
        (vec!["::-webkit-datetime-edit-fields-wrapper"], Some(vec![".form-input::-webkit-datetime-edit-fields-wrapper"]), o(vec![("padding", s("0"))])),
        (vec!["::-webkit-date-and-time-value"], Some(vec![".form-input::-webkit-date-and-time-value"]), o(vec![("min-height", s("1.5em"))])),
        (vec!["::-webkit-date-and-time-value"], Some(vec![".form-input::-webkit-date-and-time-value"]), o(vec![("text-align", s("inherit"))])),
        (vec!["::-webkit-datetime-edit"], Some(vec![".form-input::-webkit-datetime-edit"]), o(vec![("display", s("inline-flex"))])),
        (
            vec![
                "::-webkit-datetime-edit",
                "::-webkit-datetime-edit-year-field",
                "::-webkit-datetime-edit-month-field",
                "::-webkit-datetime-edit-day-field",
                "::-webkit-datetime-edit-hour-field",
                "::-webkit-datetime-edit-minute-field",
                "::-webkit-datetime-edit-second-field",
                "::-webkit-datetime-edit-millisecond-field",
                "::-webkit-datetime-edit-meridiem-field",
            ],
            Some(vec![
                ".form-input::-webkit-datetime-edit",
                ".form-input::-webkit-datetime-edit-year-field",
                ".form-input::-webkit-datetime-edit-month-field",
                ".form-input::-webkit-datetime-edit-day-field",
                ".form-input::-webkit-datetime-edit-hour-field",
                ".form-input::-webkit-datetime-edit-minute-field",
                ".form-input::-webkit-datetime-edit-second-field",
                ".form-input::-webkit-datetime-edit-millisecond-field",
                ".form-input::-webkit-datetime-edit-meridiem-field",
            ]),
            o(vec![("padding-top", J::Num(0.0)), ("padding-bottom", J::Num(0.0))]),
        ),
        (
            vec!["select"],
            Some(vec![".form-select"]),
            o(vec![
                (
                    "background-image",
                    url(format!(
                        "<svg xmlns=\"http://www.w3.org/2000/svg\" fill=\"none\" viewBox=\"0 0 20 20\"><path stroke=\"{chevron}\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"1.5\" d=\"M6 8l4 4 4-4\"/></svg>"
                    )),
                ),
                ("background-position", s(&format!("right {} center", sp("2").to_js_string()))),
                ("background-repeat", s("no-repeat")),
                ("background-size", s("1.5em 1.5em")),
                ("padding-right", sp("10")),
                ("print-color-adjust", s("exact")),
            ]),
        ),
        (
            vec!["[multiple]", "[size]:where(select:not([size=\"1\"]))"],
            Some(vec![".form-select:where([size]:not([size=\"1\"]))"]),
            o(vec![
                ("background-image", s("initial")),
                ("background-position", s("initial")),
                ("background-repeat", s("unset")),
                ("background-size", s("initial")),
                ("padding-right", sp("3")),
                ("print-color-adjust", s("unset")),
            ]),
        ),
        (
            vec!["[type='checkbox']", "[type='radio']"],
            Some(vec![".form-checkbox", ".form-radio"]),
            o(vec![
                ("appearance", s("none")),
                ("padding", s("0")),
                ("print-color-adjust", s("exact")),
                ("display", s("inline-block")),
                ("vertical-align", s("middle")),
                ("background-origin", s("border-box")),
                ("user-select", s("none")),
                ("flex-shrink", s("0")),
                ("height", sp("4")),
                ("width", sp("4")),
                ("color", resolve_color(&blue, "--tw-text-opacity")),
                ("background-color", s("#fff")),
                ("border-color", resolve_color(&gray, "--tw-border-opacity")),
                ("border-width", border_width.clone()),
                ("--tw-shadow", s("0 0 #0000")),
            ]),
        ),
        (vec!["[type='checkbox']"], Some(vec![".form-checkbox"]), o(vec![("border-radius", radius_none.clone())])),
        (vec!["[type='radio']"], Some(vec![".form-radio"]), o(vec![("border-radius", s("100%"))])),
        (
            vec!["[type='checkbox']:focus", "[type='radio']:focus"],
            Some(vec![".form-checkbox:focus", ".form-radio:focus"]),
            o(vec![
                ("outline", s("2px solid transparent")),
                ("outline-offset", s("2px")),
                ("--tw-ring-inset", s("var(--tw-empty,/*!*/ /*!*/)")),
                ("--tw-ring-offset-width", s("2px")),
                ("--tw-ring-offset-color", s("#fff")),
                ("--tw-ring-color", resolve_color(&blue, "--tw-ring-opacity")),
                ("--tw-ring-offset-shadow", s("var(--tw-ring-inset) 0 0 0 var(--tw-ring-offset-width) var(--tw-ring-offset-color)")),
                ("--tw-ring-shadow", s("var(--tw-ring-inset) 0 0 0 calc(2px + var(--tw-ring-offset-width)) var(--tw-ring-color)")),
                ("box-shadow", s("var(--tw-ring-offset-shadow), var(--tw-ring-shadow), var(--tw-shadow)")),
            ]),
        ),
        (
            vec!["[type='checkbox']:checked", "[type='radio']:checked"],
            Some(vec![".form-checkbox:checked", ".form-radio:checked"]),
            o(vec![
                ("border-color", s("transparent")),
                ("background-color", s("currentColor")),
                ("background-size", s("100% 100%")),
                ("background-position", s("center")),
                ("background-repeat", s("no-repeat")),
            ]),
        ),
        (
            vec!["[type='checkbox']:checked"],
            Some(vec![".form-checkbox:checked"]),
            o(vec![
                (
                    "background-image",
                    url("<svg viewBox=\"0 0 16 16\" fill=\"white\" xmlns=\"http://www.w3.org/2000/svg\"><path d=\"M12.207 4.793a1 1 0 010 1.414l-5 5a1 1 0 01-1.414 0l-2-2a1 1 0 011.414-1.414L6.5 9.086l4.293-4.293a1 1 0 011.414 0z\"/></svg>".into()),
                ),
                ("@media (forced-colors: active) ", forced()),
            ]),
        ),
        (
            vec!["[type='radio']:checked"],
            Some(vec![".form-radio:checked"]),
            o(vec![
                ("background-image", url("<svg viewBox=\"0 0 16 16\" fill=\"white\" xmlns=\"http://www.w3.org/2000/svg\"><circle cx=\"8\" cy=\"8\" r=\"3\"/></svg>".into())),
                ("@media (forced-colors: active) ", forced()),
            ]),
        ),
        (
            vec!["[type='checkbox']:checked:hover", "[type='checkbox']:checked:focus", "[type='radio']:checked:hover", "[type='radio']:checked:focus"],
            Some(vec![".form-checkbox:checked:hover", ".form-checkbox:checked:focus", ".form-radio:checked:hover", ".form-radio:checked:focus"]),
            o(vec![("border-color", s("transparent")), ("background-color", s("currentColor"))]),
        ),
        (
            vec!["[type='checkbox']:indeterminate"],
            Some(vec![".form-checkbox:indeterminate"]),
            o(vec![
                (
                    "background-image",
                    url("<svg xmlns=\"http://www.w3.org/2000/svg\" fill=\"none\" viewBox=\"0 0 16 16\"><path stroke=\"white\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"2\" d=\"M4 8h8\"/></svg>".into()),
                ),
                ("border-color", s("transparent")),
                ("background-color", s("currentColor")),
                ("background-size", s("100% 100%")),
                ("background-position", s("center")),
                ("background-repeat", s("no-repeat")),
                ("@media (forced-colors: active) ", forced()),
            ]),
        ),
        (
            vec!["[type='checkbox']:indeterminate:hover", "[type='checkbox']:indeterminate:focus"],
            Some(vec![".form-checkbox:indeterminate:hover", ".form-checkbox:indeterminate:focus"]),
            o(vec![("border-color", s("transparent")), ("background-color", s("currentColor"))]),
        ),
        (
            vec!["[type='file']"],
            None,
            o(vec![
                ("background", s("unset")),
                ("border-color", s("inherit")),
                ("border-width", s("0")),
                ("border-radius", s("0")),
                ("padding", s("0")),
                ("font-size", s("unset")),
                ("line-height", s("inherit")),
            ]),
        ),
        (vec!["[type='file']:focus"], None, o(vec![("outline", J::Arr(vec![s("1px solid ButtonText"), s("1px auto -webkit-focus-ring-color")]))])),
    ];

    let strategy_rules = |base: bool| -> J {
        J::Arr(
            rules
                .iter()
                .filter_map(|(b, c, styles)| {
                    let selectors = if base { Some(b) } else { c.as_ref() }?;
                    Some(J::Obj(
                        JObj::new().with(&selectors.join(","), styles.clone()),
                    ))
                })
                .collect(),
        )
    };
    if strategy.iter().any(|s| s == "base") {
        call(api, "addBase", &[strategy_rules(true)])?;
    }
    if strategy.iter().any(|s| s == "class") {
        call(api, "addComponents", &[strategy_rules(false)])?;
    }
    Ok(())
}

pub fn plugin() -> J {
    with_options(handler, |_| o(vec![]))
}
