//! `@tailwindcss/typography` 0.5.19's `styles.js`, generated from it: the `typography` theme.

use super::{o, s};
use crate::tw::js::J;

pub fn styles() -> J {
    o(vec![
        (
            "DEFAULT",
            o(vec![(
                "css",
                J::Arr(vec![
                    o(vec![
                        ("color", s("var(--tw-prose-body)")),
                        ("maxWidth", s("65ch")),
                        ("p", o(vec![])),
                        (
                            "[class~=\"lead\"]",
                            o(vec![("color", s("var(--tw-prose-lead)"))]),
                        ),
                        (
                            "a",
                            o(vec![
                                ("color", s("var(--tw-prose-links)")),
                                ("textDecoration", s("underline")),
                                ("fontWeight", s("500")),
                            ]),
                        ),
                        (
                            "strong",
                            o(vec![
                                ("color", s("var(--tw-prose-bold)")),
                                ("fontWeight", s("600")),
                            ]),
                        ),
                        ("a strong", o(vec![("color", s("inherit"))])),
                        ("blockquote strong", o(vec![("color", s("inherit"))])),
                        ("thead th strong", o(vec![("color", s("inherit"))])),
                        ("ol", o(vec![("listStyleType", s("decimal"))])),
                        (
                            "ol[type=\"A\"]",
                            o(vec![("listStyleType", s("upper-alpha"))]),
                        ),
                        (
                            "ol[type=\"a\"]",
                            o(vec![("listStyleType", s("lower-alpha"))]),
                        ),
                        (
                            "ol[type=\"A\" s]",
                            o(vec![("listStyleType", s("upper-alpha"))]),
                        ),
                        (
                            "ol[type=\"a\" s]",
                            o(vec![("listStyleType", s("lower-alpha"))]),
                        ),
                        (
                            "ol[type=\"I\"]",
                            o(vec![("listStyleType", s("upper-roman"))]),
                        ),
                        (
                            "ol[type=\"i\"]",
                            o(vec![("listStyleType", s("lower-roman"))]),
                        ),
                        (
                            "ol[type=\"I\" s]",
                            o(vec![("listStyleType", s("upper-roman"))]),
                        ),
                        (
                            "ol[type=\"i\" s]",
                            o(vec![("listStyleType", s("lower-roman"))]),
                        ),
                        ("ol[type=\"1\"]", o(vec![("listStyleType", s("decimal"))])),
                        ("ul", o(vec![("listStyleType", s("disc"))])),
                        (
                            "ol > li::marker",
                            o(vec![
                                ("fontWeight", s("400")),
                                ("color", s("var(--tw-prose-counters)")),
                            ]),
                        ),
                        (
                            "ul > li::marker",
                            o(vec![("color", s("var(--tw-prose-bullets)"))]),
                        ),
                        (
                            "dt",
                            o(vec![
                                ("color", s("var(--tw-prose-headings)")),
                                ("fontWeight", s("600")),
                            ]),
                        ),
                        (
                            "hr",
                            o(vec![
                                ("borderColor", s("var(--tw-prose-hr)")),
                                ("borderTopWidth", s("1px")),
                            ]),
                        ),
                        (
                            "blockquote",
                            o(vec![
                                ("fontWeight", s("500")),
                                ("fontStyle", s("italic")),
                                ("color", s("var(--tw-prose-quotes)")),
                                ("borderInlineStartWidth", s("0.25rem")),
                                ("borderInlineStartColor", s("var(--tw-prose-quote-borders)")),
                                ("quotes", s("\"\\201C\"\"\\201D\"\"\\2018\"\"\\2019\"")),
                            ]),
                        ),
                        (
                            "blockquote p:first-of-type::before",
                            o(vec![("content", s("open-quote"))]),
                        ),
                        (
                            "blockquote p:last-of-type::after",
                            o(vec![("content", s("close-quote"))]),
                        ),
                        (
                            "h1",
                            o(vec![
                                ("color", s("var(--tw-prose-headings)")),
                                ("fontWeight", s("800")),
                            ]),
                        ),
                        (
                            "h1 strong",
                            o(vec![("fontWeight", s("900")), ("color", s("inherit"))]),
                        ),
                        (
                            "h2",
                            o(vec![
                                ("color", s("var(--tw-prose-headings)")),
                                ("fontWeight", s("700")),
                            ]),
                        ),
                        (
                            "h2 strong",
                            o(vec![("fontWeight", s("800")), ("color", s("inherit"))]),
                        ),
                        (
                            "h3",
                            o(vec![
                                ("color", s("var(--tw-prose-headings)")),
                                ("fontWeight", s("600")),
                            ]),
                        ),
                        (
                            "h3 strong",
                            o(vec![("fontWeight", s("700")), ("color", s("inherit"))]),
                        ),
                        (
                            "h4",
                            o(vec![
                                ("color", s("var(--tw-prose-headings)")),
                                ("fontWeight", s("600")),
                            ]),
                        ),
                        (
                            "h4 strong",
                            o(vec![("fontWeight", s("700")), ("color", s("inherit"))]),
                        ),
                        ("img", o(vec![])),
                        ("picture", o(vec![("display", s("block"))])),
                        ("video", o(vec![])),
                        (
                            "kbd",
                            o(vec![
                                ("fontWeight", s("500")),
                                ("fontFamily", s("inherit")),
                                ("color", s("var(--tw-prose-kbd)")),
                                (
                                    "boxShadow",
                                    s(
                                        "0 0 0 1px var(--tw-prose-kbd-shadows), 0 3px 0 var(--tw-prose-kbd-shadows)",
                                    ),
                                ),
                            ]),
                        ),
                        (
                            "code",
                            o(vec![
                                ("color", s("var(--tw-prose-code)")),
                                ("fontWeight", s("600")),
                            ]),
                        ),
                        ("code::before", o(vec![("content", s("\"`\""))])),
                        ("code::after", o(vec![("content", s("\"`\""))])),
                        ("a code", o(vec![("color", s("inherit"))])),
                        ("h1 code", o(vec![("color", s("inherit"))])),
                        ("h2 code", o(vec![("color", s("inherit"))])),
                        ("h3 code", o(vec![("color", s("inherit"))])),
                        ("h4 code", o(vec![("color", s("inherit"))])),
                        ("blockquote code", o(vec![("color", s("inherit"))])),
                        ("thead th code", o(vec![("color", s("inherit"))])),
                        (
                            "pre",
                            o(vec![
                                ("color", s("var(--tw-prose-pre-code)")),
                                ("backgroundColor", s("var(--tw-prose-pre-bg)")),
                                ("overflowX", s("auto")),
                                ("fontWeight", s("400")),
                            ]),
                        ),
                        (
                            "pre code",
                            o(vec![
                                ("backgroundColor", s("transparent")),
                                ("borderWidth", s("0")),
                                ("borderRadius", s("0")),
                                ("padding", s("0")),
                                ("fontWeight", s("inherit")),
                                ("color", s("inherit")),
                                ("fontSize", s("inherit")),
                                ("fontFamily", s("inherit")),
                                ("lineHeight", s("inherit")),
                            ]),
                        ),
                        ("pre code::before", o(vec![("content", s("none"))])),
                        ("pre code::after", o(vec![("content", s("none"))])),
                        (
                            "table",
                            o(vec![
                                ("width", s("100%")),
                                ("tableLayout", s("auto")),
                                ("marginTop", s("2em")),
                                ("marginBottom", s("2em")),
                            ]),
                        ),
                        (
                            "thead",
                            o(vec![
                                ("borderBottomWidth", s("1px")),
                                ("borderBottomColor", s("var(--tw-prose-th-borders)")),
                            ]),
                        ),
                        (
                            "thead th",
                            o(vec![
                                ("color", s("var(--tw-prose-headings)")),
                                ("fontWeight", s("600")),
                                ("verticalAlign", s("bottom")),
                            ]),
                        ),
                        (
                            "tbody tr",
                            o(vec![
                                ("borderBottomWidth", s("1px")),
                                ("borderBottomColor", s("var(--tw-prose-td-borders)")),
                            ]),
                        ),
                        (
                            "tbody tr:last-child",
                            o(vec![("borderBottomWidth", s("0"))]),
                        ),
                        ("tbody td", o(vec![("verticalAlign", s("baseline"))])),
                        (
                            "tfoot",
                            o(vec![
                                ("borderTopWidth", s("1px")),
                                ("borderTopColor", s("var(--tw-prose-th-borders)")),
                            ]),
                        ),
                        ("tfoot td", o(vec![("verticalAlign", s("top"))])),
                        ("th, td", o(vec![("textAlign", s("start"))])),
                        ("figure > *", o(vec![])),
                        (
                            "figcaption",
                            o(vec![("color", s("var(--tw-prose-captions)"))]),
                        ),
                    ]),
                    o(vec![
                        ("--tw-prose-body", s("oklch(37.3% 0.034 259.733)")),
                        ("--tw-prose-headings", s("oklch(21% 0.034 264.665)")),
                        ("--tw-prose-lead", s("oklch(44.6% 0.03 256.802)")),
                        ("--tw-prose-links", s("oklch(21% 0.034 264.665)")),
                        ("--tw-prose-bold", s("oklch(21% 0.034 264.665)")),
                        ("--tw-prose-counters", s("oklch(55.1% 0.027 264.364)")),
                        ("--tw-prose-bullets", s("oklch(87.2% 0.01 258.338)")),
                        ("--tw-prose-hr", s("oklch(92.8% 0.006 264.531)")),
                        ("--tw-prose-quotes", s("oklch(21% 0.034 264.665)")),
                        ("--tw-prose-quote-borders", s("oklch(92.8% 0.006 264.531)")),
                        ("--tw-prose-captions", s("oklch(55.1% 0.027 264.364)")),
                        ("--tw-prose-kbd", s("oklch(21% 0.034 264.665)")),
                        (
                            "--tw-prose-kbd-shadows",
                            s("color-mix(in oklab, oklch(21% 0.034 264.665) 10%, transparent)"),
                        ),
                        ("--tw-prose-code", s("oklch(21% 0.034 264.665)")),
                        ("--tw-prose-pre-code", s("oklch(92.8% 0.006 264.531)")),
                        ("--tw-prose-pre-bg", s("oklch(27.8% 0.033 256.848)")),
                        ("--tw-prose-th-borders", s("oklch(87.2% 0.01 258.338)")),
                        ("--tw-prose-td-borders", s("oklch(92.8% 0.006 264.531)")),
                        ("--tw-prose-invert-body", s("oklch(87.2% 0.01 258.338)")),
                        ("--tw-prose-invert-headings", s("#fff")),
                        ("--tw-prose-invert-lead", s("oklch(70.7% 0.022 261.325)")),
                        ("--tw-prose-invert-links", s("#fff")),
                        ("--tw-prose-invert-bold", s("#fff")),
                        (
                            "--tw-prose-invert-counters",
                            s("oklch(70.7% 0.022 261.325)"),
                        ),
                        ("--tw-prose-invert-bullets", s("oklch(44.6% 0.03 256.802)")),
                        ("--tw-prose-invert-hr", s("oklch(37.3% 0.034 259.733)")),
                        ("--tw-prose-invert-quotes", s("oklch(96.7% 0.003 264.542)")),
                        (
                            "--tw-prose-invert-quote-borders",
                            s("oklch(37.3% 0.034 259.733)"),
                        ),
                        (
                            "--tw-prose-invert-captions",
                            s("oklch(70.7% 0.022 261.325)"),
                        ),
                        ("--tw-prose-invert-kbd", s("#fff")),
                        ("--tw-prose-invert-kbd-shadows", s("rgb(255 255 255 / 10%)")),
                        ("--tw-prose-invert-code", s("#fff")),
                        ("--tw-prose-invert-pre-code", s("oklch(87.2% 0.01 258.338)")),
                        ("--tw-prose-invert-pre-bg", s("rgb(0 0 0 / 50%)")),
                        (
                            "--tw-prose-invert-th-borders",
                            s("oklch(44.6% 0.03 256.802)"),
                        ),
                        (
                            "--tw-prose-invert-td-borders",
                            s("oklch(37.3% 0.034 259.733)"),
                        ),
                    ]),
                    o(vec![
                        ("fontSize", s("1rem")),
                        ("lineHeight", s("1.75")),
                        (
                            "p",
                            o(vec![
                                ("marginTop", s("1.25em")),
                                ("marginBottom", s("1.25em")),
                            ]),
                        ),
                        (
                            "[class~=\"lead\"]",
                            o(vec![
                                ("fontSize", s("1.25em")),
                                ("lineHeight", s("1.6")),
                                ("marginTop", s("1.2em")),
                                ("marginBottom", s("1.2em")),
                            ]),
                        ),
                        (
                            "blockquote",
                            o(vec![
                                ("marginTop", s("1.6em")),
                                ("marginBottom", s("1.6em")),
                                ("paddingInlineStart", s("1em")),
                            ]),
                        ),
                        (
                            "h1",
                            o(vec![
                                ("fontSize", s("2.25em")),
                                ("marginTop", s("0")),
                                ("marginBottom", s("0.8888889em")),
                                ("lineHeight", s("1.1111111")),
                            ]),
                        ),
                        (
                            "h2",
                            o(vec![
                                ("fontSize", s("1.5em")),
                                ("marginTop", s("2em")),
                                ("marginBottom", s("1em")),
                                ("lineHeight", s("1.3333333")),
                            ]),
                        ),
                        (
                            "h3",
                            o(vec![
                                ("fontSize", s("1.25em")),
                                ("marginTop", s("1.6em")),
                                ("marginBottom", s("0.6em")),
                                ("lineHeight", s("1.6")),
                            ]),
                        ),
                        (
                            "h4",
                            o(vec![
                                ("marginTop", s("1.5em")),
                                ("marginBottom", s("0.5em")),
                                ("lineHeight", s("1.5")),
                            ]),
                        ),
                        (
                            "img",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "picture",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "picture > img",
                            o(vec![("marginTop", s("0")), ("marginBottom", s("0"))]),
                        ),
                        (
                            "video",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "kbd",
                            o(vec![
                                ("fontSize", s("0.875em")),
                                ("borderRadius", s("0.3125rem")),
                                ("paddingTop", s("0.1875em")),
                                ("paddingInlineEnd", s("0.375em")),
                                ("paddingBottom", s("0.1875em")),
                                ("paddingInlineStart", s("0.375em")),
                            ]),
                        ),
                        ("code", o(vec![("fontSize", s("0.875em"))])),
                        ("h2 code", o(vec![("fontSize", s("0.875em"))])),
                        ("h3 code", o(vec![("fontSize", s("0.9em"))])),
                        (
                            "pre",
                            o(vec![
                                ("fontSize", s("0.875em")),
                                ("lineHeight", s("1.7142857")),
                                ("marginTop", s("1.7142857em")),
                                ("marginBottom", s("1.7142857em")),
                                ("borderRadius", s("0.375rem")),
                                ("paddingTop", s("0.8571429em")),
                                ("paddingInlineEnd", s("1.1428571em")),
                                ("paddingBottom", s("0.8571429em")),
                                ("paddingInlineStart", s("1.1428571em")),
                            ]),
                        ),
                        (
                            "ol",
                            o(vec![
                                ("marginTop", s("1.25em")),
                                ("marginBottom", s("1.25em")),
                                ("paddingInlineStart", s("1.625em")),
                            ]),
                        ),
                        (
                            "ul",
                            o(vec![
                                ("marginTop", s("1.25em")),
                                ("marginBottom", s("1.25em")),
                                ("paddingInlineStart", s("1.625em")),
                            ]),
                        ),
                        (
                            "li",
                            o(vec![
                                ("marginTop", s("0.5em")),
                                ("marginBottom", s("0.5em")),
                            ]),
                        ),
                        ("ol > li", o(vec![("paddingInlineStart", s("0.375em"))])),
                        ("ul > li", o(vec![("paddingInlineStart", s("0.375em"))])),
                        (
                            "> ul > li p",
                            o(vec![
                                ("marginTop", s("0.75em")),
                                ("marginBottom", s("0.75em")),
                            ]),
                        ),
                        (
                            "> ul > li > p:first-child",
                            o(vec![("marginTop", s("1.25em"))]),
                        ),
                        (
                            "> ul > li > p:last-child",
                            o(vec![("marginBottom", s("1.25em"))]),
                        ),
                        (
                            "> ol > li > p:first-child",
                            o(vec![("marginTop", s("1.25em"))]),
                        ),
                        (
                            "> ol > li > p:last-child",
                            o(vec![("marginBottom", s("1.25em"))]),
                        ),
                        (
                            "ul ul, ul ol, ol ul, ol ol",
                            o(vec![
                                ("marginTop", s("0.75em")),
                                ("marginBottom", s("0.75em")),
                            ]),
                        ),
                        (
                            "dl",
                            o(vec![
                                ("marginTop", s("1.25em")),
                                ("marginBottom", s("1.25em")),
                            ]),
                        ),
                        ("dt", o(vec![("marginTop", s("1.25em"))])),
                        (
                            "dd",
                            o(vec![
                                ("marginTop", s("0.5em")),
                                ("paddingInlineStart", s("1.625em")),
                            ]),
                        ),
                        (
                            "hr",
                            o(vec![("marginTop", s("3em")), ("marginBottom", s("3em"))]),
                        ),
                        ("hr + *", o(vec![("marginTop", s("0"))])),
                        ("h2 + *", o(vec![("marginTop", s("0"))])),
                        ("h3 + *", o(vec![("marginTop", s("0"))])),
                        ("h4 + *", o(vec![("marginTop", s("0"))])),
                        (
                            "table",
                            o(vec![
                                ("fontSize", s("0.875em")),
                                ("lineHeight", s("1.7142857")),
                            ]),
                        ),
                        (
                            "thead th",
                            o(vec![
                                ("paddingInlineEnd", s("0.5714286em")),
                                ("paddingBottom", s("0.5714286em")),
                                ("paddingInlineStart", s("0.5714286em")),
                            ]),
                        ),
                        (
                            "thead th:first-child",
                            o(vec![("paddingInlineStart", s("0"))]),
                        ),
                        ("thead th:last-child", o(vec![("paddingInlineEnd", s("0"))])),
                        (
                            "tbody td, tfoot td",
                            o(vec![
                                ("paddingTop", s("0.5714286em")),
                                ("paddingInlineEnd", s("0.5714286em")),
                                ("paddingBottom", s("0.5714286em")),
                                ("paddingInlineStart", s("0.5714286em")),
                            ]),
                        ),
                        (
                            "tbody td:first-child, tfoot td:first-child",
                            o(vec![("paddingInlineStart", s("0"))]),
                        ),
                        (
                            "tbody td:last-child, tfoot td:last-child",
                            o(vec![("paddingInlineEnd", s("0"))]),
                        ),
                        (
                            "figure",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "figure > *",
                            o(vec![("marginTop", s("0")), ("marginBottom", s("0"))]),
                        ),
                        (
                            "figcaption",
                            o(vec![
                                ("fontSize", s("0.875em")),
                                ("lineHeight", s("1.4285714")),
                                ("marginTop", s("0.8571429em")),
                            ]),
                        ),
                    ]),
                    o(vec![
                        ("> :first-child", o(vec![("marginTop", s("0"))])),
                        ("> :last-child", o(vec![("marginBottom", s("0"))])),
                    ]),
                ]),
            )]),
        ),
        (
            "sm",
            o(vec![(
                "css",
                J::Arr(vec![
                    o(vec![
                        ("fontSize", s("0.875rem")),
                        ("lineHeight", s("1.7142857")),
                        (
                            "p",
                            o(vec![
                                ("marginTop", s("1.1428571em")),
                                ("marginBottom", s("1.1428571em")),
                            ]),
                        ),
                        (
                            "[class~=\"lead\"]",
                            o(vec![
                                ("fontSize", s("1.2857143em")),
                                ("lineHeight", s("1.5555556")),
                                ("marginTop", s("0.8888889em")),
                                ("marginBottom", s("0.8888889em")),
                            ]),
                        ),
                        (
                            "blockquote",
                            o(vec![
                                ("marginTop", s("1.3333333em")),
                                ("marginBottom", s("1.3333333em")),
                                ("paddingInlineStart", s("1.1111111em")),
                            ]),
                        ),
                        (
                            "h1",
                            o(vec![
                                ("fontSize", s("2.1428571em")),
                                ("marginTop", s("0")),
                                ("marginBottom", s("0.8em")),
                                ("lineHeight", s("1.2")),
                            ]),
                        ),
                        (
                            "h2",
                            o(vec![
                                ("fontSize", s("1.4285714em")),
                                ("marginTop", s("1.6em")),
                                ("marginBottom", s("0.8em")),
                                ("lineHeight", s("1.4")),
                            ]),
                        ),
                        (
                            "h3",
                            o(vec![
                                ("fontSize", s("1.2857143em")),
                                ("marginTop", s("1.5555556em")),
                                ("marginBottom", s("0.4444444em")),
                                ("lineHeight", s("1.5555556")),
                            ]),
                        ),
                        (
                            "h4",
                            o(vec![
                                ("marginTop", s("1.4285714em")),
                                ("marginBottom", s("0.5714286em")),
                                ("lineHeight", s("1.4285714")),
                            ]),
                        ),
                        (
                            "img",
                            o(vec![
                                ("marginTop", s("1.7142857em")),
                                ("marginBottom", s("1.7142857em")),
                            ]),
                        ),
                        (
                            "picture",
                            o(vec![
                                ("marginTop", s("1.7142857em")),
                                ("marginBottom", s("1.7142857em")),
                            ]),
                        ),
                        (
                            "picture > img",
                            o(vec![("marginTop", s("0")), ("marginBottom", s("0"))]),
                        ),
                        (
                            "video",
                            o(vec![
                                ("marginTop", s("1.7142857em")),
                                ("marginBottom", s("1.7142857em")),
                            ]),
                        ),
                        (
                            "kbd",
                            o(vec![
                                ("fontSize", s("0.8571429em")),
                                ("borderRadius", s("0.3125rem")),
                                ("paddingTop", s("0.1428571em")),
                                ("paddingInlineEnd", s("0.3571429em")),
                                ("paddingBottom", s("0.1428571em")),
                                ("paddingInlineStart", s("0.3571429em")),
                            ]),
                        ),
                        ("code", o(vec![("fontSize", s("0.8571429em"))])),
                        ("h2 code", o(vec![("fontSize", s("0.9em"))])),
                        ("h3 code", o(vec![("fontSize", s("0.8888889em"))])),
                        (
                            "pre",
                            o(vec![
                                ("fontSize", s("0.8571429em")),
                                ("lineHeight", s("1.6666667")),
                                ("marginTop", s("1.6666667em")),
                                ("marginBottom", s("1.6666667em")),
                                ("borderRadius", s("0.25rem")),
                                ("paddingTop", s("0.6666667em")),
                                ("paddingInlineEnd", s("1em")),
                                ("paddingBottom", s("0.6666667em")),
                                ("paddingInlineStart", s("1em")),
                            ]),
                        ),
                        (
                            "ol",
                            o(vec![
                                ("marginTop", s("1.1428571em")),
                                ("marginBottom", s("1.1428571em")),
                                ("paddingInlineStart", s("1.5714286em")),
                            ]),
                        ),
                        (
                            "ul",
                            o(vec![
                                ("marginTop", s("1.1428571em")),
                                ("marginBottom", s("1.1428571em")),
                                ("paddingInlineStart", s("1.5714286em")),
                            ]),
                        ),
                        (
                            "li",
                            o(vec![
                                ("marginTop", s("0.2857143em")),
                                ("marginBottom", s("0.2857143em")),
                            ]),
                        ),
                        ("ol > li", o(vec![("paddingInlineStart", s("0.4285714em"))])),
                        ("ul > li", o(vec![("paddingInlineStart", s("0.4285714em"))])),
                        (
                            "> ul > li p",
                            o(vec![
                                ("marginTop", s("0.5714286em")),
                                ("marginBottom", s("0.5714286em")),
                            ]),
                        ),
                        (
                            "> ul > li > p:first-child",
                            o(vec![("marginTop", s("1.1428571em"))]),
                        ),
                        (
                            "> ul > li > p:last-child",
                            o(vec![("marginBottom", s("1.1428571em"))]),
                        ),
                        (
                            "> ol > li > p:first-child",
                            o(vec![("marginTop", s("1.1428571em"))]),
                        ),
                        (
                            "> ol > li > p:last-child",
                            o(vec![("marginBottom", s("1.1428571em"))]),
                        ),
                        (
                            "ul ul, ul ol, ol ul, ol ol",
                            o(vec![
                                ("marginTop", s("0.5714286em")),
                                ("marginBottom", s("0.5714286em")),
                            ]),
                        ),
                        (
                            "dl",
                            o(vec![
                                ("marginTop", s("1.1428571em")),
                                ("marginBottom", s("1.1428571em")),
                            ]),
                        ),
                        ("dt", o(vec![("marginTop", s("1.1428571em"))])),
                        (
                            "dd",
                            o(vec![
                                ("marginTop", s("0.2857143em")),
                                ("paddingInlineStart", s("1.5714286em")),
                            ]),
                        ),
                        (
                            "hr",
                            o(vec![
                                ("marginTop", s("2.8571429em")),
                                ("marginBottom", s("2.8571429em")),
                            ]),
                        ),
                        ("hr + *", o(vec![("marginTop", s("0"))])),
                        ("h2 + *", o(vec![("marginTop", s("0"))])),
                        ("h3 + *", o(vec![("marginTop", s("0"))])),
                        ("h4 + *", o(vec![("marginTop", s("0"))])),
                        (
                            "table",
                            o(vec![
                                ("fontSize", s("0.8571429em")),
                                ("lineHeight", s("1.5")),
                            ]),
                        ),
                        (
                            "thead th",
                            o(vec![
                                ("paddingInlineEnd", s("1em")),
                                ("paddingBottom", s("0.6666667em")),
                                ("paddingInlineStart", s("1em")),
                            ]),
                        ),
                        (
                            "thead th:first-child",
                            o(vec![("paddingInlineStart", s("0"))]),
                        ),
                        ("thead th:last-child", o(vec![("paddingInlineEnd", s("0"))])),
                        (
                            "tbody td, tfoot td",
                            o(vec![
                                ("paddingTop", s("0.6666667em")),
                                ("paddingInlineEnd", s("1em")),
                                ("paddingBottom", s("0.6666667em")),
                                ("paddingInlineStart", s("1em")),
                            ]),
                        ),
                        (
                            "tbody td:first-child, tfoot td:first-child",
                            o(vec![("paddingInlineStart", s("0"))]),
                        ),
                        (
                            "tbody td:last-child, tfoot td:last-child",
                            o(vec![("paddingInlineEnd", s("0"))]),
                        ),
                        (
                            "figure",
                            o(vec![
                                ("marginTop", s("1.7142857em")),
                                ("marginBottom", s("1.7142857em")),
                            ]),
                        ),
                        (
                            "figure > *",
                            o(vec![("marginTop", s("0")), ("marginBottom", s("0"))]),
                        ),
                        (
                            "figcaption",
                            o(vec![
                                ("fontSize", s("0.8571429em")),
                                ("lineHeight", s("1.3333333")),
                                ("marginTop", s("0.6666667em")),
                            ]),
                        ),
                    ]),
                    o(vec![
                        ("> :first-child", o(vec![("marginTop", s("0"))])),
                        ("> :last-child", o(vec![("marginBottom", s("0"))])),
                    ]),
                ]),
            )]),
        ),
        (
            "base",
            o(vec![(
                "css",
                J::Arr(vec![
                    o(vec![
                        ("fontSize", s("1rem")),
                        ("lineHeight", s("1.75")),
                        (
                            "p",
                            o(vec![
                                ("marginTop", s("1.25em")),
                                ("marginBottom", s("1.25em")),
                            ]),
                        ),
                        (
                            "[class~=\"lead\"]",
                            o(vec![
                                ("fontSize", s("1.25em")),
                                ("lineHeight", s("1.6")),
                                ("marginTop", s("1.2em")),
                                ("marginBottom", s("1.2em")),
                            ]),
                        ),
                        (
                            "blockquote",
                            o(vec![
                                ("marginTop", s("1.6em")),
                                ("marginBottom", s("1.6em")),
                                ("paddingInlineStart", s("1em")),
                            ]),
                        ),
                        (
                            "h1",
                            o(vec![
                                ("fontSize", s("2.25em")),
                                ("marginTop", s("0")),
                                ("marginBottom", s("0.8888889em")),
                                ("lineHeight", s("1.1111111")),
                            ]),
                        ),
                        (
                            "h2",
                            o(vec![
                                ("fontSize", s("1.5em")),
                                ("marginTop", s("2em")),
                                ("marginBottom", s("1em")),
                                ("lineHeight", s("1.3333333")),
                            ]),
                        ),
                        (
                            "h3",
                            o(vec![
                                ("fontSize", s("1.25em")),
                                ("marginTop", s("1.6em")),
                                ("marginBottom", s("0.6em")),
                                ("lineHeight", s("1.6")),
                            ]),
                        ),
                        (
                            "h4",
                            o(vec![
                                ("marginTop", s("1.5em")),
                                ("marginBottom", s("0.5em")),
                                ("lineHeight", s("1.5")),
                            ]),
                        ),
                        (
                            "img",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "picture",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "picture > img",
                            o(vec![("marginTop", s("0")), ("marginBottom", s("0"))]),
                        ),
                        (
                            "video",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "kbd",
                            o(vec![
                                ("fontSize", s("0.875em")),
                                ("borderRadius", s("0.3125rem")),
                                ("paddingTop", s("0.1875em")),
                                ("paddingInlineEnd", s("0.375em")),
                                ("paddingBottom", s("0.1875em")),
                                ("paddingInlineStart", s("0.375em")),
                            ]),
                        ),
                        ("code", o(vec![("fontSize", s("0.875em"))])),
                        ("h2 code", o(vec![("fontSize", s("0.875em"))])),
                        ("h3 code", o(vec![("fontSize", s("0.9em"))])),
                        (
                            "pre",
                            o(vec![
                                ("fontSize", s("0.875em")),
                                ("lineHeight", s("1.7142857")),
                                ("marginTop", s("1.7142857em")),
                                ("marginBottom", s("1.7142857em")),
                                ("borderRadius", s("0.375rem")),
                                ("paddingTop", s("0.8571429em")),
                                ("paddingInlineEnd", s("1.1428571em")),
                                ("paddingBottom", s("0.8571429em")),
                                ("paddingInlineStart", s("1.1428571em")),
                            ]),
                        ),
                        (
                            "ol",
                            o(vec![
                                ("marginTop", s("1.25em")),
                                ("marginBottom", s("1.25em")),
                                ("paddingInlineStart", s("1.625em")),
                            ]),
                        ),
                        (
                            "ul",
                            o(vec![
                                ("marginTop", s("1.25em")),
                                ("marginBottom", s("1.25em")),
                                ("paddingInlineStart", s("1.625em")),
                            ]),
                        ),
                        (
                            "li",
                            o(vec![
                                ("marginTop", s("0.5em")),
                                ("marginBottom", s("0.5em")),
                            ]),
                        ),
                        ("ol > li", o(vec![("paddingInlineStart", s("0.375em"))])),
                        ("ul > li", o(vec![("paddingInlineStart", s("0.375em"))])),
                        (
                            "> ul > li p",
                            o(vec![
                                ("marginTop", s("0.75em")),
                                ("marginBottom", s("0.75em")),
                            ]),
                        ),
                        (
                            "> ul > li > p:first-child",
                            o(vec![("marginTop", s("1.25em"))]),
                        ),
                        (
                            "> ul > li > p:last-child",
                            o(vec![("marginBottom", s("1.25em"))]),
                        ),
                        (
                            "> ol > li > p:first-child",
                            o(vec![("marginTop", s("1.25em"))]),
                        ),
                        (
                            "> ol > li > p:last-child",
                            o(vec![("marginBottom", s("1.25em"))]),
                        ),
                        (
                            "ul ul, ul ol, ol ul, ol ol",
                            o(vec![
                                ("marginTop", s("0.75em")),
                                ("marginBottom", s("0.75em")),
                            ]),
                        ),
                        (
                            "dl",
                            o(vec![
                                ("marginTop", s("1.25em")),
                                ("marginBottom", s("1.25em")),
                            ]),
                        ),
                        ("dt", o(vec![("marginTop", s("1.25em"))])),
                        (
                            "dd",
                            o(vec![
                                ("marginTop", s("0.5em")),
                                ("paddingInlineStart", s("1.625em")),
                            ]),
                        ),
                        (
                            "hr",
                            o(vec![("marginTop", s("3em")), ("marginBottom", s("3em"))]),
                        ),
                        ("hr + *", o(vec![("marginTop", s("0"))])),
                        ("h2 + *", o(vec![("marginTop", s("0"))])),
                        ("h3 + *", o(vec![("marginTop", s("0"))])),
                        ("h4 + *", o(vec![("marginTop", s("0"))])),
                        (
                            "table",
                            o(vec![
                                ("fontSize", s("0.875em")),
                                ("lineHeight", s("1.7142857")),
                            ]),
                        ),
                        (
                            "thead th",
                            o(vec![
                                ("paddingInlineEnd", s("0.5714286em")),
                                ("paddingBottom", s("0.5714286em")),
                                ("paddingInlineStart", s("0.5714286em")),
                            ]),
                        ),
                        (
                            "thead th:first-child",
                            o(vec![("paddingInlineStart", s("0"))]),
                        ),
                        ("thead th:last-child", o(vec![("paddingInlineEnd", s("0"))])),
                        (
                            "tbody td, tfoot td",
                            o(vec![
                                ("paddingTop", s("0.5714286em")),
                                ("paddingInlineEnd", s("0.5714286em")),
                                ("paddingBottom", s("0.5714286em")),
                                ("paddingInlineStart", s("0.5714286em")),
                            ]),
                        ),
                        (
                            "tbody td:first-child, tfoot td:first-child",
                            o(vec![("paddingInlineStart", s("0"))]),
                        ),
                        (
                            "tbody td:last-child, tfoot td:last-child",
                            o(vec![("paddingInlineEnd", s("0"))]),
                        ),
                        (
                            "figure",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "figure > *",
                            o(vec![("marginTop", s("0")), ("marginBottom", s("0"))]),
                        ),
                        (
                            "figcaption",
                            o(vec![
                                ("fontSize", s("0.875em")),
                                ("lineHeight", s("1.4285714")),
                                ("marginTop", s("0.8571429em")),
                            ]),
                        ),
                    ]),
                    o(vec![
                        ("> :first-child", o(vec![("marginTop", s("0"))])),
                        ("> :last-child", o(vec![("marginBottom", s("0"))])),
                    ]),
                ]),
            )]),
        ),
        (
            "lg",
            o(vec![(
                "css",
                J::Arr(vec![
                    o(vec![
                        ("fontSize", s("1.125rem")),
                        ("lineHeight", s("1.7777778")),
                        (
                            "p",
                            o(vec![
                                ("marginTop", s("1.3333333em")),
                                ("marginBottom", s("1.3333333em")),
                            ]),
                        ),
                        (
                            "[class~=\"lead\"]",
                            o(vec![
                                ("fontSize", s("1.2222222em")),
                                ("lineHeight", s("1.4545455")),
                                ("marginTop", s("1.0909091em")),
                                ("marginBottom", s("1.0909091em")),
                            ]),
                        ),
                        (
                            "blockquote",
                            o(vec![
                                ("marginTop", s("1.6666667em")),
                                ("marginBottom", s("1.6666667em")),
                                ("paddingInlineStart", s("1em")),
                            ]),
                        ),
                        (
                            "h1",
                            o(vec![
                                ("fontSize", s("2.6666667em")),
                                ("marginTop", s("0")),
                                ("marginBottom", s("0.8333333em")),
                                ("lineHeight", s("1")),
                            ]),
                        ),
                        (
                            "h2",
                            o(vec![
                                ("fontSize", s("1.6666667em")),
                                ("marginTop", s("1.8666667em")),
                                ("marginBottom", s("1.0666667em")),
                                ("lineHeight", s("1.3333333")),
                            ]),
                        ),
                        (
                            "h3",
                            o(vec![
                                ("fontSize", s("1.3333333em")),
                                ("marginTop", s("1.6666667em")),
                                ("marginBottom", s("0.6666667em")),
                                ("lineHeight", s("1.5")),
                            ]),
                        ),
                        (
                            "h4",
                            o(vec![
                                ("marginTop", s("1.7777778em")),
                                ("marginBottom", s("0.4444444em")),
                                ("lineHeight", s("1.5555556")),
                            ]),
                        ),
                        (
                            "img",
                            o(vec![
                                ("marginTop", s("1.7777778em")),
                                ("marginBottom", s("1.7777778em")),
                            ]),
                        ),
                        (
                            "picture",
                            o(vec![
                                ("marginTop", s("1.7777778em")),
                                ("marginBottom", s("1.7777778em")),
                            ]),
                        ),
                        (
                            "picture > img",
                            o(vec![("marginTop", s("0")), ("marginBottom", s("0"))]),
                        ),
                        (
                            "video",
                            o(vec![
                                ("marginTop", s("1.7777778em")),
                                ("marginBottom", s("1.7777778em")),
                            ]),
                        ),
                        (
                            "kbd",
                            o(vec![
                                ("fontSize", s("0.8888889em")),
                                ("borderRadius", s("0.3125rem")),
                                ("paddingTop", s("0.2222222em")),
                                ("paddingInlineEnd", s("0.4444444em")),
                                ("paddingBottom", s("0.2222222em")),
                                ("paddingInlineStart", s("0.4444444em")),
                            ]),
                        ),
                        ("code", o(vec![("fontSize", s("0.8888889em"))])),
                        ("h2 code", o(vec![("fontSize", s("0.8666667em"))])),
                        ("h3 code", o(vec![("fontSize", s("0.875em"))])),
                        (
                            "pre",
                            o(vec![
                                ("fontSize", s("0.8888889em")),
                                ("lineHeight", s("1.75")),
                                ("marginTop", s("2em")),
                                ("marginBottom", s("2em")),
                                ("borderRadius", s("0.375rem")),
                                ("paddingTop", s("1em")),
                                ("paddingInlineEnd", s("1.5em")),
                                ("paddingBottom", s("1em")),
                                ("paddingInlineStart", s("1.5em")),
                            ]),
                        ),
                        (
                            "ol",
                            o(vec![
                                ("marginTop", s("1.3333333em")),
                                ("marginBottom", s("1.3333333em")),
                                ("paddingInlineStart", s("1.5555556em")),
                            ]),
                        ),
                        (
                            "ul",
                            o(vec![
                                ("marginTop", s("1.3333333em")),
                                ("marginBottom", s("1.3333333em")),
                                ("paddingInlineStart", s("1.5555556em")),
                            ]),
                        ),
                        (
                            "li",
                            o(vec![
                                ("marginTop", s("0.6666667em")),
                                ("marginBottom", s("0.6666667em")),
                            ]),
                        ),
                        ("ol > li", o(vec![("paddingInlineStart", s("0.4444444em"))])),
                        ("ul > li", o(vec![("paddingInlineStart", s("0.4444444em"))])),
                        (
                            "> ul > li p",
                            o(vec![
                                ("marginTop", s("0.8888889em")),
                                ("marginBottom", s("0.8888889em")),
                            ]),
                        ),
                        (
                            "> ul > li > p:first-child",
                            o(vec![("marginTop", s("1.3333333em"))]),
                        ),
                        (
                            "> ul > li > p:last-child",
                            o(vec![("marginBottom", s("1.3333333em"))]),
                        ),
                        (
                            "> ol > li > p:first-child",
                            o(vec![("marginTop", s("1.3333333em"))]),
                        ),
                        (
                            "> ol > li > p:last-child",
                            o(vec![("marginBottom", s("1.3333333em"))]),
                        ),
                        (
                            "ul ul, ul ol, ol ul, ol ol",
                            o(vec![
                                ("marginTop", s("0.8888889em")),
                                ("marginBottom", s("0.8888889em")),
                            ]),
                        ),
                        (
                            "dl",
                            o(vec![
                                ("marginTop", s("1.3333333em")),
                                ("marginBottom", s("1.3333333em")),
                            ]),
                        ),
                        ("dt", o(vec![("marginTop", s("1.3333333em"))])),
                        (
                            "dd",
                            o(vec![
                                ("marginTop", s("0.6666667em")),
                                ("paddingInlineStart", s("1.5555556em")),
                            ]),
                        ),
                        (
                            "hr",
                            o(vec![
                                ("marginTop", s("3.1111111em")),
                                ("marginBottom", s("3.1111111em")),
                            ]),
                        ),
                        ("hr + *", o(vec![("marginTop", s("0"))])),
                        ("h2 + *", o(vec![("marginTop", s("0"))])),
                        ("h3 + *", o(vec![("marginTop", s("0"))])),
                        ("h4 + *", o(vec![("marginTop", s("0"))])),
                        (
                            "table",
                            o(vec![
                                ("fontSize", s("0.8888889em")),
                                ("lineHeight", s("1.5")),
                            ]),
                        ),
                        (
                            "thead th",
                            o(vec![
                                ("paddingInlineEnd", s("0.75em")),
                                ("paddingBottom", s("0.75em")),
                                ("paddingInlineStart", s("0.75em")),
                            ]),
                        ),
                        (
                            "thead th:first-child",
                            o(vec![("paddingInlineStart", s("0"))]),
                        ),
                        ("thead th:last-child", o(vec![("paddingInlineEnd", s("0"))])),
                        (
                            "tbody td, tfoot td",
                            o(vec![
                                ("paddingTop", s("0.75em")),
                                ("paddingInlineEnd", s("0.75em")),
                                ("paddingBottom", s("0.75em")),
                                ("paddingInlineStart", s("0.75em")),
                            ]),
                        ),
                        (
                            "tbody td:first-child, tfoot td:first-child",
                            o(vec![("paddingInlineStart", s("0"))]),
                        ),
                        (
                            "tbody td:last-child, tfoot td:last-child",
                            o(vec![("paddingInlineEnd", s("0"))]),
                        ),
                        (
                            "figure",
                            o(vec![
                                ("marginTop", s("1.7777778em")),
                                ("marginBottom", s("1.7777778em")),
                            ]),
                        ),
                        (
                            "figure > *",
                            o(vec![("marginTop", s("0")), ("marginBottom", s("0"))]),
                        ),
                        (
                            "figcaption",
                            o(vec![
                                ("fontSize", s("0.8888889em")),
                                ("lineHeight", s("1.5")),
                                ("marginTop", s("1em")),
                            ]),
                        ),
                    ]),
                    o(vec![
                        ("> :first-child", o(vec![("marginTop", s("0"))])),
                        ("> :last-child", o(vec![("marginBottom", s("0"))])),
                    ]),
                ]),
            )]),
        ),
        (
            "xl",
            o(vec![(
                "css",
                J::Arr(vec![
                    o(vec![
                        ("fontSize", s("1.25rem")),
                        ("lineHeight", s("1.8")),
                        (
                            "p",
                            o(vec![
                                ("marginTop", s("1.2em")),
                                ("marginBottom", s("1.2em")),
                            ]),
                        ),
                        (
                            "[class~=\"lead\"]",
                            o(vec![
                                ("fontSize", s("1.2em")),
                                ("lineHeight", s("1.5")),
                                ("marginTop", s("1em")),
                                ("marginBottom", s("1em")),
                            ]),
                        ),
                        (
                            "blockquote",
                            o(vec![
                                ("marginTop", s("1.6em")),
                                ("marginBottom", s("1.6em")),
                                ("paddingInlineStart", s("1.0666667em")),
                            ]),
                        ),
                        (
                            "h1",
                            o(vec![
                                ("fontSize", s("2.8em")),
                                ("marginTop", s("0")),
                                ("marginBottom", s("0.8571429em")),
                                ("lineHeight", s("1")),
                            ]),
                        ),
                        (
                            "h2",
                            o(vec![
                                ("fontSize", s("1.8em")),
                                ("marginTop", s("1.5555556em")),
                                ("marginBottom", s("0.8888889em")),
                                ("lineHeight", s("1.1111111")),
                            ]),
                        ),
                        (
                            "h3",
                            o(vec![
                                ("fontSize", s("1.5em")),
                                ("marginTop", s("1.6em")),
                                ("marginBottom", s("0.6666667em")),
                                ("lineHeight", s("1.3333333")),
                            ]),
                        ),
                        (
                            "h4",
                            o(vec![
                                ("marginTop", s("1.8em")),
                                ("marginBottom", s("0.6em")),
                                ("lineHeight", s("1.6")),
                            ]),
                        ),
                        (
                            "img",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "picture",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "picture > img",
                            o(vec![("marginTop", s("0")), ("marginBottom", s("0"))]),
                        ),
                        (
                            "video",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "kbd",
                            o(vec![
                                ("fontSize", s("0.9em")),
                                ("borderRadius", s("0.3125rem")),
                                ("paddingTop", s("0.25em")),
                                ("paddingInlineEnd", s("0.4em")),
                                ("paddingBottom", s("0.25em")),
                                ("paddingInlineStart", s("0.4em")),
                            ]),
                        ),
                        ("code", o(vec![("fontSize", s("0.9em"))])),
                        ("h2 code", o(vec![("fontSize", s("0.8611111em"))])),
                        ("h3 code", o(vec![("fontSize", s("0.9em"))])),
                        (
                            "pre",
                            o(vec![
                                ("fontSize", s("0.9em")),
                                ("lineHeight", s("1.7777778")),
                                ("marginTop", s("2em")),
                                ("marginBottom", s("2em")),
                                ("borderRadius", s("0.5rem")),
                                ("paddingTop", s("1.1111111em")),
                                ("paddingInlineEnd", s("1.3333333em")),
                                ("paddingBottom", s("1.1111111em")),
                                ("paddingInlineStart", s("1.3333333em")),
                            ]),
                        ),
                        (
                            "ol",
                            o(vec![
                                ("marginTop", s("1.2em")),
                                ("marginBottom", s("1.2em")),
                                ("paddingInlineStart", s("1.6em")),
                            ]),
                        ),
                        (
                            "ul",
                            o(vec![
                                ("marginTop", s("1.2em")),
                                ("marginBottom", s("1.2em")),
                                ("paddingInlineStart", s("1.6em")),
                            ]),
                        ),
                        (
                            "li",
                            o(vec![
                                ("marginTop", s("0.6em")),
                                ("marginBottom", s("0.6em")),
                            ]),
                        ),
                        ("ol > li", o(vec![("paddingInlineStart", s("0.4em"))])),
                        ("ul > li", o(vec![("paddingInlineStart", s("0.4em"))])),
                        (
                            "> ul > li p",
                            o(vec![
                                ("marginTop", s("0.8em")),
                                ("marginBottom", s("0.8em")),
                            ]),
                        ),
                        (
                            "> ul > li > p:first-child",
                            o(vec![("marginTop", s("1.2em"))]),
                        ),
                        (
                            "> ul > li > p:last-child",
                            o(vec![("marginBottom", s("1.2em"))]),
                        ),
                        (
                            "> ol > li > p:first-child",
                            o(vec![("marginTop", s("1.2em"))]),
                        ),
                        (
                            "> ol > li > p:last-child",
                            o(vec![("marginBottom", s("1.2em"))]),
                        ),
                        (
                            "ul ul, ul ol, ol ul, ol ol",
                            o(vec![
                                ("marginTop", s("0.8em")),
                                ("marginBottom", s("0.8em")),
                            ]),
                        ),
                        (
                            "dl",
                            o(vec![
                                ("marginTop", s("1.2em")),
                                ("marginBottom", s("1.2em")),
                            ]),
                        ),
                        ("dt", o(vec![("marginTop", s("1.2em"))])),
                        (
                            "dd",
                            o(vec![
                                ("marginTop", s("0.6em")),
                                ("paddingInlineStart", s("1.6em")),
                            ]),
                        ),
                        (
                            "hr",
                            o(vec![
                                ("marginTop", s("2.8em")),
                                ("marginBottom", s("2.8em")),
                            ]),
                        ),
                        ("hr + *", o(vec![("marginTop", s("0"))])),
                        ("h2 + *", o(vec![("marginTop", s("0"))])),
                        ("h3 + *", o(vec![("marginTop", s("0"))])),
                        ("h4 + *", o(vec![("marginTop", s("0"))])),
                        (
                            "table",
                            o(vec![
                                ("fontSize", s("0.9em")),
                                ("lineHeight", s("1.5555556")),
                            ]),
                        ),
                        (
                            "thead th",
                            o(vec![
                                ("paddingInlineEnd", s("0.6666667em")),
                                ("paddingBottom", s("0.8888889em")),
                                ("paddingInlineStart", s("0.6666667em")),
                            ]),
                        ),
                        (
                            "thead th:first-child",
                            o(vec![("paddingInlineStart", s("0"))]),
                        ),
                        ("thead th:last-child", o(vec![("paddingInlineEnd", s("0"))])),
                        (
                            "tbody td, tfoot td",
                            o(vec![
                                ("paddingTop", s("0.8888889em")),
                                ("paddingInlineEnd", s("0.6666667em")),
                                ("paddingBottom", s("0.8888889em")),
                                ("paddingInlineStart", s("0.6666667em")),
                            ]),
                        ),
                        (
                            "tbody td:first-child, tfoot td:first-child",
                            o(vec![("paddingInlineStart", s("0"))]),
                        ),
                        (
                            "tbody td:last-child, tfoot td:last-child",
                            o(vec![("paddingInlineEnd", s("0"))]),
                        ),
                        (
                            "figure",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "figure > *",
                            o(vec![("marginTop", s("0")), ("marginBottom", s("0"))]),
                        ),
                        (
                            "figcaption",
                            o(vec![
                                ("fontSize", s("0.9em")),
                                ("lineHeight", s("1.5555556")),
                                ("marginTop", s("1em")),
                            ]),
                        ),
                    ]),
                    o(vec![
                        ("> :first-child", o(vec![("marginTop", s("0"))])),
                        ("> :last-child", o(vec![("marginBottom", s("0"))])),
                    ]),
                ]),
            )]),
        ),
        (
            "2xl",
            o(vec![(
                "css",
                J::Arr(vec![
                    o(vec![
                        ("fontSize", s("1.5rem")),
                        ("lineHeight", s("1.6666667")),
                        (
                            "p",
                            o(vec![
                                ("marginTop", s("1.3333333em")),
                                ("marginBottom", s("1.3333333em")),
                            ]),
                        ),
                        (
                            "[class~=\"lead\"]",
                            o(vec![
                                ("fontSize", s("1.25em")),
                                ("lineHeight", s("1.4666667")),
                                ("marginTop", s("1.0666667em")),
                                ("marginBottom", s("1.0666667em")),
                            ]),
                        ),
                        (
                            "blockquote",
                            o(vec![
                                ("marginTop", s("1.7777778em")),
                                ("marginBottom", s("1.7777778em")),
                                ("paddingInlineStart", s("1.1111111em")),
                            ]),
                        ),
                        (
                            "h1",
                            o(vec![
                                ("fontSize", s("2.6666667em")),
                                ("marginTop", s("0")),
                                ("marginBottom", s("0.875em")),
                                ("lineHeight", s("1")),
                            ]),
                        ),
                        (
                            "h2",
                            o(vec![
                                ("fontSize", s("2em")),
                                ("marginTop", s("1.5em")),
                                ("marginBottom", s("0.8333333em")),
                                ("lineHeight", s("1.0833333")),
                            ]),
                        ),
                        (
                            "h3",
                            o(vec![
                                ("fontSize", s("1.5em")),
                                ("marginTop", s("1.5555556em")),
                                ("marginBottom", s("0.6666667em")),
                                ("lineHeight", s("1.2222222")),
                            ]),
                        ),
                        (
                            "h4",
                            o(vec![
                                ("marginTop", s("1.6666667em")),
                                ("marginBottom", s("0.6666667em")),
                                ("lineHeight", s("1.5")),
                            ]),
                        ),
                        (
                            "img",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "picture",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "picture > img",
                            o(vec![("marginTop", s("0")), ("marginBottom", s("0"))]),
                        ),
                        (
                            "video",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "kbd",
                            o(vec![
                                ("fontSize", s("0.8333333em")),
                                ("borderRadius", s("0.375rem")),
                                ("paddingTop", s("0.25em")),
                                ("paddingInlineEnd", s("0.3333333em")),
                                ("paddingBottom", s("0.25em")),
                                ("paddingInlineStart", s("0.3333333em")),
                            ]),
                        ),
                        ("code", o(vec![("fontSize", s("0.8333333em"))])),
                        ("h2 code", o(vec![("fontSize", s("0.875em"))])),
                        ("h3 code", o(vec![("fontSize", s("0.8888889em"))])),
                        (
                            "pre",
                            o(vec![
                                ("fontSize", s("0.8333333em")),
                                ("lineHeight", s("1.8")),
                                ("marginTop", s("2em")),
                                ("marginBottom", s("2em")),
                                ("borderRadius", s("0.5rem")),
                                ("paddingTop", s("1.2em")),
                                ("paddingInlineEnd", s("1.6em")),
                                ("paddingBottom", s("1.2em")),
                                ("paddingInlineStart", s("1.6em")),
                            ]),
                        ),
                        (
                            "ol",
                            o(vec![
                                ("marginTop", s("1.3333333em")),
                                ("marginBottom", s("1.3333333em")),
                                ("paddingInlineStart", s("1.5833333em")),
                            ]),
                        ),
                        (
                            "ul",
                            o(vec![
                                ("marginTop", s("1.3333333em")),
                                ("marginBottom", s("1.3333333em")),
                                ("paddingInlineStart", s("1.5833333em")),
                            ]),
                        ),
                        (
                            "li",
                            o(vec![
                                ("marginTop", s("0.5em")),
                                ("marginBottom", s("0.5em")),
                            ]),
                        ),
                        ("ol > li", o(vec![("paddingInlineStart", s("0.4166667em"))])),
                        ("ul > li", o(vec![("paddingInlineStart", s("0.4166667em"))])),
                        (
                            "> ul > li p",
                            o(vec![
                                ("marginTop", s("0.8333333em")),
                                ("marginBottom", s("0.8333333em")),
                            ]),
                        ),
                        (
                            "> ul > li > p:first-child",
                            o(vec![("marginTop", s("1.3333333em"))]),
                        ),
                        (
                            "> ul > li > p:last-child",
                            o(vec![("marginBottom", s("1.3333333em"))]),
                        ),
                        (
                            "> ol > li > p:first-child",
                            o(vec![("marginTop", s("1.3333333em"))]),
                        ),
                        (
                            "> ol > li > p:last-child",
                            o(vec![("marginBottom", s("1.3333333em"))]),
                        ),
                        (
                            "ul ul, ul ol, ol ul, ol ol",
                            o(vec![
                                ("marginTop", s("0.6666667em")),
                                ("marginBottom", s("0.6666667em")),
                            ]),
                        ),
                        (
                            "dl",
                            o(vec![
                                ("marginTop", s("1.3333333em")),
                                ("marginBottom", s("1.3333333em")),
                            ]),
                        ),
                        ("dt", o(vec![("marginTop", s("1.3333333em"))])),
                        (
                            "dd",
                            o(vec![
                                ("marginTop", s("0.5em")),
                                ("paddingInlineStart", s("1.5833333em")),
                            ]),
                        ),
                        (
                            "hr",
                            o(vec![("marginTop", s("3em")), ("marginBottom", s("3em"))]),
                        ),
                        ("hr + *", o(vec![("marginTop", s("0"))])),
                        ("h2 + *", o(vec![("marginTop", s("0"))])),
                        ("h3 + *", o(vec![("marginTop", s("0"))])),
                        ("h4 + *", o(vec![("marginTop", s("0"))])),
                        (
                            "table",
                            o(vec![
                                ("fontSize", s("0.8333333em")),
                                ("lineHeight", s("1.4")),
                            ]),
                        ),
                        (
                            "thead th",
                            o(vec![
                                ("paddingInlineEnd", s("0.6em")),
                                ("paddingBottom", s("0.8em")),
                                ("paddingInlineStart", s("0.6em")),
                            ]),
                        ),
                        (
                            "thead th:first-child",
                            o(vec![("paddingInlineStart", s("0"))]),
                        ),
                        ("thead th:last-child", o(vec![("paddingInlineEnd", s("0"))])),
                        (
                            "tbody td, tfoot td",
                            o(vec![
                                ("paddingTop", s("0.8em")),
                                ("paddingInlineEnd", s("0.6em")),
                                ("paddingBottom", s("0.8em")),
                                ("paddingInlineStart", s("0.6em")),
                            ]),
                        ),
                        (
                            "tbody td:first-child, tfoot td:first-child",
                            o(vec![("paddingInlineStart", s("0"))]),
                        ),
                        (
                            "tbody td:last-child, tfoot td:last-child",
                            o(vec![("paddingInlineEnd", s("0"))]),
                        ),
                        (
                            "figure",
                            o(vec![("marginTop", s("2em")), ("marginBottom", s("2em"))]),
                        ),
                        (
                            "figure > *",
                            o(vec![("marginTop", s("0")), ("marginBottom", s("0"))]),
                        ),
                        (
                            "figcaption",
                            o(vec![
                                ("fontSize", s("0.8333333em")),
                                ("lineHeight", s("1.6")),
                                ("marginTop", s("1em")),
                            ]),
                        ),
                    ]),
                    o(vec![
                        ("> :first-child", o(vec![("marginTop", s("0"))])),
                        ("> :last-child", o(vec![("marginBottom", s("0"))])),
                    ]),
                ]),
            )]),
        ),
        (
            "slate",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-body", s("oklch(37.2% 0.044 257.287)")),
                    ("--tw-prose-headings", s("oklch(20.8% 0.042 265.755)")),
                    ("--tw-prose-lead", s("oklch(44.6% 0.043 257.281)")),
                    ("--tw-prose-links", s("oklch(20.8% 0.042 265.755)")),
                    ("--tw-prose-bold", s("oklch(20.8% 0.042 265.755)")),
                    ("--tw-prose-counters", s("oklch(55.4% 0.046 257.417)")),
                    ("--tw-prose-bullets", s("oklch(86.9% 0.022 252.894)")),
                    ("--tw-prose-hr", s("oklch(92.9% 0.013 255.508)")),
                    ("--tw-prose-quotes", s("oklch(20.8% 0.042 265.755)")),
                    ("--tw-prose-quote-borders", s("oklch(92.9% 0.013 255.508)")),
                    ("--tw-prose-captions", s("oklch(55.4% 0.046 257.417)")),
                    ("--tw-prose-kbd", s("oklch(20.8% 0.042 265.755)")),
                    (
                        "--tw-prose-kbd-shadows",
                        s("color-mix(in oklab, oklch(20.8% 0.042 265.755) 10%, transparent)"),
                    ),
                    ("--tw-prose-code", s("oklch(20.8% 0.042 265.755)")),
                    ("--tw-prose-pre-code", s("oklch(92.9% 0.013 255.508)")),
                    ("--tw-prose-pre-bg", s("oklch(27.9% 0.041 260.031)")),
                    ("--tw-prose-th-borders", s("oklch(86.9% 0.022 252.894)")),
                    ("--tw-prose-td-borders", s("oklch(92.9% 0.013 255.508)")),
                    ("--tw-prose-invert-body", s("oklch(86.9% 0.022 252.894)")),
                    ("--tw-prose-invert-headings", s("#fff")),
                    ("--tw-prose-invert-lead", s("oklch(70.4% 0.04 256.788)")),
                    ("--tw-prose-invert-links", s("#fff")),
                    ("--tw-prose-invert-bold", s("#fff")),
                    ("--tw-prose-invert-counters", s("oklch(70.4% 0.04 256.788)")),
                    ("--tw-prose-invert-bullets", s("oklch(44.6% 0.043 257.281)")),
                    ("--tw-prose-invert-hr", s("oklch(37.2% 0.044 257.287)")),
                    ("--tw-prose-invert-quotes", s("oklch(96.8% 0.007 247.896)")),
                    (
                        "--tw-prose-invert-quote-borders",
                        s("oklch(37.2% 0.044 257.287)"),
                    ),
                    ("--tw-prose-invert-captions", s("oklch(70.4% 0.04 256.788)")),
                    ("--tw-prose-invert-kbd", s("#fff")),
                    ("--tw-prose-invert-kbd-shadows", s("rgb(255 255 255 / 10%)")),
                    ("--tw-prose-invert-code", s("#fff")),
                    (
                        "--tw-prose-invert-pre-code",
                        s("oklch(86.9% 0.022 252.894)"),
                    ),
                    ("--tw-prose-invert-pre-bg", s("rgb(0 0 0 / 50%)")),
                    (
                        "--tw-prose-invert-th-borders",
                        s("oklch(44.6% 0.043 257.281)"),
                    ),
                    (
                        "--tw-prose-invert-td-borders",
                        s("oklch(37.2% 0.044 257.287)"),
                    ),
                ]),
            )]),
        ),
        (
            "gray",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-body", s("oklch(37.3% 0.034 259.733)")),
                    ("--tw-prose-headings", s("oklch(21% 0.034 264.665)")),
                    ("--tw-prose-lead", s("oklch(44.6% 0.03 256.802)")),
                    ("--tw-prose-links", s("oklch(21% 0.034 264.665)")),
                    ("--tw-prose-bold", s("oklch(21% 0.034 264.665)")),
                    ("--tw-prose-counters", s("oklch(55.1% 0.027 264.364)")),
                    ("--tw-prose-bullets", s("oklch(87.2% 0.01 258.338)")),
                    ("--tw-prose-hr", s("oklch(92.8% 0.006 264.531)")),
                    ("--tw-prose-quotes", s("oklch(21% 0.034 264.665)")),
                    ("--tw-prose-quote-borders", s("oklch(92.8% 0.006 264.531)")),
                    ("--tw-prose-captions", s("oklch(55.1% 0.027 264.364)")),
                    ("--tw-prose-kbd", s("oklch(21% 0.034 264.665)")),
                    (
                        "--tw-prose-kbd-shadows",
                        s("color-mix(in oklab, oklch(21% 0.034 264.665) 10%, transparent)"),
                    ),
                    ("--tw-prose-code", s("oklch(21% 0.034 264.665)")),
                    ("--tw-prose-pre-code", s("oklch(92.8% 0.006 264.531)")),
                    ("--tw-prose-pre-bg", s("oklch(27.8% 0.033 256.848)")),
                    ("--tw-prose-th-borders", s("oklch(87.2% 0.01 258.338)")),
                    ("--tw-prose-td-borders", s("oklch(92.8% 0.006 264.531)")),
                    ("--tw-prose-invert-body", s("oklch(87.2% 0.01 258.338)")),
                    ("--tw-prose-invert-headings", s("#fff")),
                    ("--tw-prose-invert-lead", s("oklch(70.7% 0.022 261.325)")),
                    ("--tw-prose-invert-links", s("#fff")),
                    ("--tw-prose-invert-bold", s("#fff")),
                    (
                        "--tw-prose-invert-counters",
                        s("oklch(70.7% 0.022 261.325)"),
                    ),
                    ("--tw-prose-invert-bullets", s("oklch(44.6% 0.03 256.802)")),
                    ("--tw-prose-invert-hr", s("oklch(37.3% 0.034 259.733)")),
                    ("--tw-prose-invert-quotes", s("oklch(96.7% 0.003 264.542)")),
                    (
                        "--tw-prose-invert-quote-borders",
                        s("oklch(37.3% 0.034 259.733)"),
                    ),
                    (
                        "--tw-prose-invert-captions",
                        s("oklch(70.7% 0.022 261.325)"),
                    ),
                    ("--tw-prose-invert-kbd", s("#fff")),
                    ("--tw-prose-invert-kbd-shadows", s("rgb(255 255 255 / 10%)")),
                    ("--tw-prose-invert-code", s("#fff")),
                    ("--tw-prose-invert-pre-code", s("oklch(87.2% 0.01 258.338)")),
                    ("--tw-prose-invert-pre-bg", s("rgb(0 0 0 / 50%)")),
                    (
                        "--tw-prose-invert-th-borders",
                        s("oklch(44.6% 0.03 256.802)"),
                    ),
                    (
                        "--tw-prose-invert-td-borders",
                        s("oklch(37.3% 0.034 259.733)"),
                    ),
                ]),
            )]),
        ),
        (
            "zinc",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-body", s("oklch(37% 0.013 285.805)")),
                    ("--tw-prose-headings", s("oklch(21% 0.006 285.885)")),
                    ("--tw-prose-lead", s("oklch(44.2% 0.017 285.786)")),
                    ("--tw-prose-links", s("oklch(21% 0.006 285.885)")),
                    ("--tw-prose-bold", s("oklch(21% 0.006 285.885)")),
                    ("--tw-prose-counters", s("oklch(55.2% 0.016 285.938)")),
                    ("--tw-prose-bullets", s("oklch(87.1% 0.006 286.286)")),
                    ("--tw-prose-hr", s("oklch(92% 0.004 286.32)")),
                    ("--tw-prose-quotes", s("oklch(21% 0.006 285.885)")),
                    ("--tw-prose-quote-borders", s("oklch(92% 0.004 286.32)")),
                    ("--tw-prose-captions", s("oklch(55.2% 0.016 285.938)")),
                    ("--tw-prose-kbd", s("oklch(21% 0.006 285.885)")),
                    (
                        "--tw-prose-kbd-shadows",
                        s("color-mix(in oklab, oklch(21% 0.006 285.885) 10%, transparent)"),
                    ),
                    ("--tw-prose-code", s("oklch(21% 0.006 285.885)")),
                    ("--tw-prose-pre-code", s("oklch(92% 0.004 286.32)")),
                    ("--tw-prose-pre-bg", s("oklch(27.4% 0.006 286.033)")),
                    ("--tw-prose-th-borders", s("oklch(87.1% 0.006 286.286)")),
                    ("--tw-prose-td-borders", s("oklch(92% 0.004 286.32)")),
                    ("--tw-prose-invert-body", s("oklch(87.1% 0.006 286.286)")),
                    ("--tw-prose-invert-headings", s("#fff")),
                    ("--tw-prose-invert-lead", s("oklch(70.5% 0.015 286.067)")),
                    ("--tw-prose-invert-links", s("#fff")),
                    ("--tw-prose-invert-bold", s("#fff")),
                    (
                        "--tw-prose-invert-counters",
                        s("oklch(70.5% 0.015 286.067)"),
                    ),
                    ("--tw-prose-invert-bullets", s("oklch(44.2% 0.017 285.786)")),
                    ("--tw-prose-invert-hr", s("oklch(37% 0.013 285.805)")),
                    ("--tw-prose-invert-quotes", s("oklch(96.7% 0.001 286.375)")),
                    (
                        "--tw-prose-invert-quote-borders",
                        s("oklch(37% 0.013 285.805)"),
                    ),
                    (
                        "--tw-prose-invert-captions",
                        s("oklch(70.5% 0.015 286.067)"),
                    ),
                    ("--tw-prose-invert-kbd", s("#fff")),
                    ("--tw-prose-invert-kbd-shadows", s("rgb(255 255 255 / 10%)")),
                    ("--tw-prose-invert-code", s("#fff")),
                    (
                        "--tw-prose-invert-pre-code",
                        s("oklch(87.1% 0.006 286.286)"),
                    ),
                    ("--tw-prose-invert-pre-bg", s("rgb(0 0 0 / 50%)")),
                    (
                        "--tw-prose-invert-th-borders",
                        s("oklch(44.2% 0.017 285.786)"),
                    ),
                    (
                        "--tw-prose-invert-td-borders",
                        s("oklch(37% 0.013 285.805)"),
                    ),
                ]),
            )]),
        ),
        (
            "neutral",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-body", s("oklch(37.1% 0 none)")),
                    ("--tw-prose-headings", s("oklch(20.5% 0 none)")),
                    ("--tw-prose-lead", s("oklch(43.9% 0 none)")),
                    ("--tw-prose-links", s("oklch(20.5% 0 none)")),
                    ("--tw-prose-bold", s("oklch(20.5% 0 none)")),
                    ("--tw-prose-counters", s("oklch(55.6% 0 none)")),
                    ("--tw-prose-bullets", s("oklch(87% 0 none)")),
                    ("--tw-prose-hr", s("oklch(92.2% 0 none)")),
                    ("--tw-prose-quotes", s("oklch(20.5% 0 none)")),
                    ("--tw-prose-quote-borders", s("oklch(92.2% 0 none)")),
                    ("--tw-prose-captions", s("oklch(55.6% 0 none)")),
                    ("--tw-prose-kbd", s("oklch(20.5% 0 none)")),
                    (
                        "--tw-prose-kbd-shadows",
                        s("color-mix(in oklab, oklch(20.5% 0 none) 10%, transparent)"),
                    ),
                    ("--tw-prose-code", s("oklch(20.5% 0 none)")),
                    ("--tw-prose-pre-code", s("oklch(92.2% 0 none)")),
                    ("--tw-prose-pre-bg", s("oklch(26.9% 0 none)")),
                    ("--tw-prose-th-borders", s("oklch(87% 0 none)")),
                    ("--tw-prose-td-borders", s("oklch(92.2% 0 none)")),
                    ("--tw-prose-invert-body", s("oklch(87% 0 none)")),
                    ("--tw-prose-invert-headings", s("#fff")),
                    ("--tw-prose-invert-lead", s("oklch(70.8% 0 none)")),
                    ("--tw-prose-invert-links", s("#fff")),
                    ("--tw-prose-invert-bold", s("#fff")),
                    ("--tw-prose-invert-counters", s("oklch(70.8% 0 none)")),
                    ("--tw-prose-invert-bullets", s("oklch(43.9% 0 none)")),
                    ("--tw-prose-invert-hr", s("oklch(37.1% 0 none)")),
                    ("--tw-prose-invert-quotes", s("oklch(97% 0 none)")),
                    ("--tw-prose-invert-quote-borders", s("oklch(37.1% 0 none)")),
                    ("--tw-prose-invert-captions", s("oklch(70.8% 0 none)")),
                    ("--tw-prose-invert-kbd", s("#fff")),
                    ("--tw-prose-invert-kbd-shadows", s("rgb(255 255 255 / 10%)")),
                    ("--tw-prose-invert-code", s("#fff")),
                    ("--tw-prose-invert-pre-code", s("oklch(87% 0 none)")),
                    ("--tw-prose-invert-pre-bg", s("rgb(0 0 0 / 50%)")),
                    ("--tw-prose-invert-th-borders", s("oklch(43.9% 0 none)")),
                    ("--tw-prose-invert-td-borders", s("oklch(37.1% 0 none)")),
                ]),
            )]),
        ),
        (
            "stone",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-body", s("oklch(37.4% 0.01 67.558)")),
                    ("--tw-prose-headings", s("oklch(21.6% 0.006 56.043)")),
                    ("--tw-prose-lead", s("oklch(44.4% 0.011 73.639)")),
                    ("--tw-prose-links", s("oklch(21.6% 0.006 56.043)")),
                    ("--tw-prose-bold", s("oklch(21.6% 0.006 56.043)")),
                    ("--tw-prose-counters", s("oklch(55.3% 0.013 58.071)")),
                    ("--tw-prose-bullets", s("oklch(86.9% 0.005 56.366)")),
                    ("--tw-prose-hr", s("oklch(92.3% 0.003 48.717)")),
                    ("--tw-prose-quotes", s("oklch(21.6% 0.006 56.043)")),
                    ("--tw-prose-quote-borders", s("oklch(92.3% 0.003 48.717)")),
                    ("--tw-prose-captions", s("oklch(55.3% 0.013 58.071)")),
                    ("--tw-prose-kbd", s("oklch(21.6% 0.006 56.043)")),
                    (
                        "--tw-prose-kbd-shadows",
                        s("color-mix(in oklab, oklch(21.6% 0.006 56.043) 10%, transparent)"),
                    ),
                    ("--tw-prose-code", s("oklch(21.6% 0.006 56.043)")),
                    ("--tw-prose-pre-code", s("oklch(92.3% 0.003 48.717)")),
                    ("--tw-prose-pre-bg", s("oklch(26.8% 0.007 34.298)")),
                    ("--tw-prose-th-borders", s("oklch(86.9% 0.005 56.366)")),
                    ("--tw-prose-td-borders", s("oklch(92.3% 0.003 48.717)")),
                    ("--tw-prose-invert-body", s("oklch(86.9% 0.005 56.366)")),
                    ("--tw-prose-invert-headings", s("#fff")),
                    ("--tw-prose-invert-lead", s("oklch(70.9% 0.01 56.259)")),
                    ("--tw-prose-invert-links", s("#fff")),
                    ("--tw-prose-invert-bold", s("#fff")),
                    ("--tw-prose-invert-counters", s("oklch(70.9% 0.01 56.259)")),
                    ("--tw-prose-invert-bullets", s("oklch(44.4% 0.011 73.639)")),
                    ("--tw-prose-invert-hr", s("oklch(37.4% 0.01 67.558)")),
                    ("--tw-prose-invert-quotes", s("oklch(97% 0.001 106.424)")),
                    (
                        "--tw-prose-invert-quote-borders",
                        s("oklch(37.4% 0.01 67.558)"),
                    ),
                    ("--tw-prose-invert-captions", s("oklch(70.9% 0.01 56.259)")),
                    ("--tw-prose-invert-kbd", s("#fff")),
                    ("--tw-prose-invert-kbd-shadows", s("rgb(255 255 255 / 10%)")),
                    ("--tw-prose-invert-code", s("#fff")),
                    ("--tw-prose-invert-pre-code", s("oklch(86.9% 0.005 56.366)")),
                    ("--tw-prose-invert-pre-bg", s("rgb(0 0 0 / 50%)")),
                    (
                        "--tw-prose-invert-th-borders",
                        s("oklch(44.4% 0.011 73.639)"),
                    ),
                    (
                        "--tw-prose-invert-td-borders",
                        s("oklch(37.4% 0.01 67.558)"),
                    ),
                ]),
            )]),
        ),
        (
            "red",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(57.7% 0.245 27.325)")),
                    ("--tw-prose-invert-links", s("oklch(63.7% 0.237 25.331)")),
                ]),
            )]),
        ),
        (
            "orange",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(64.6% 0.222 41.116)")),
                    ("--tw-prose-invert-links", s("oklch(70.5% 0.213 47.604)")),
                ]),
            )]),
        ),
        (
            "amber",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(66.6% 0.179 58.318)")),
                    ("--tw-prose-invert-links", s("oklch(76.9% 0.188 70.08)")),
                ]),
            )]),
        ),
        (
            "yellow",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(68.1% 0.162 75.834)")),
                    ("--tw-prose-invert-links", s("oklch(79.5% 0.184 86.047)")),
                ]),
            )]),
        ),
        (
            "lime",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(64.8% 0.2 131.684)")),
                    ("--tw-prose-invert-links", s("oklch(76.8% 0.233 130.85)")),
                ]),
            )]),
        ),
        (
            "green",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(62.7% 0.194 149.214)")),
                    ("--tw-prose-invert-links", s("oklch(72.3% 0.219 149.579)")),
                ]),
            )]),
        ),
        (
            "emerald",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(59.6% 0.145 163.225)")),
                    ("--tw-prose-invert-links", s("oklch(69.6% 0.17 162.48)")),
                ]),
            )]),
        ),
        (
            "teal",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(60% 0.118 184.704)")),
                    ("--tw-prose-invert-links", s("oklch(70.4% 0.14 182.503)")),
                ]),
            )]),
        ),
        (
            "cyan",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(60.9% 0.126 221.723)")),
                    ("--tw-prose-invert-links", s("oklch(71.5% 0.143 215.221)")),
                ]),
            )]),
        ),
        (
            "sky",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(58.8% 0.158 241.966)")),
                    ("--tw-prose-invert-links", s("oklch(68.5% 0.169 237.323)")),
                ]),
            )]),
        ),
        (
            "blue",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(54.6% 0.245 262.881)")),
                    ("--tw-prose-invert-links", s("oklch(62.3% 0.214 259.815)")),
                ]),
            )]),
        ),
        (
            "indigo",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(51.1% 0.262 276.966)")),
                    ("--tw-prose-invert-links", s("oklch(58.5% 0.233 277.117)")),
                ]),
            )]),
        ),
        (
            "violet",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(54.1% 0.281 293.009)")),
                    ("--tw-prose-invert-links", s("oklch(60.6% 0.25 292.717)")),
                ]),
            )]),
        ),
        (
            "purple",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(55.8% 0.288 302.321)")),
                    ("--tw-prose-invert-links", s("oklch(62.7% 0.265 303.9)")),
                ]),
            )]),
        ),
        (
            "fuchsia",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(59.1% 0.293 322.896)")),
                    ("--tw-prose-invert-links", s("oklch(66.7% 0.295 322.15)")),
                ]),
            )]),
        ),
        (
            "pink",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(59.2% 0.249 0.584)")),
                    ("--tw-prose-invert-links", s("oklch(65.6% 0.241 354.308)")),
                ]),
            )]),
        ),
        (
            "rose",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-links", s("oklch(58.6% 0.253 17.585)")),
                    ("--tw-prose-invert-links", s("oklch(64.5% 0.246 16.439)")),
                ]),
            )]),
        ),
        (
            "invert",
            o(vec![(
                "css",
                o(vec![
                    ("--tw-prose-body", s("var(--tw-prose-invert-body)")),
                    ("--tw-prose-headings", s("var(--tw-prose-invert-headings)")),
                    ("--tw-prose-lead", s("var(--tw-prose-invert-lead)")),
                    ("--tw-prose-links", s("var(--tw-prose-invert-links)")),
                    ("--tw-prose-bold", s("var(--tw-prose-invert-bold)")),
                    ("--tw-prose-counters", s("var(--tw-prose-invert-counters)")),
                    ("--tw-prose-bullets", s("var(--tw-prose-invert-bullets)")),
                    ("--tw-prose-hr", s("var(--tw-prose-invert-hr)")),
                    ("--tw-prose-quotes", s("var(--tw-prose-invert-quotes)")),
                    (
                        "--tw-prose-quote-borders",
                        s("var(--tw-prose-invert-quote-borders)"),
                    ),
                    ("--tw-prose-captions", s("var(--tw-prose-invert-captions)")),
                    ("--tw-prose-kbd", s("var(--tw-prose-invert-kbd)")),
                    (
                        "--tw-prose-kbd-shadows",
                        s("var(--tw-prose-invert-kbd-shadows)"),
                    ),
                    ("--tw-prose-code", s("var(--tw-prose-invert-code)")),
                    ("--tw-prose-pre-code", s("var(--tw-prose-invert-pre-code)")),
                    ("--tw-prose-pre-bg", s("var(--tw-prose-invert-pre-bg)")),
                    (
                        "--tw-prose-th-borders",
                        s("var(--tw-prose-invert-th-borders)"),
                    ),
                    (
                        "--tw-prose-td-borders",
                        s("var(--tw-prose-invert-td-borders)"),
                    ),
                ]),
            )]),
        ),
    ])
}
