const plugin = require("tailwindcss/plugin");

module.exports = plugin(
  function ({ addUtilities, matchUtilities, addVariant, addComponents, theme }) {
    addUtilities({ ".content-auto": { "content-visibility": "auto" } });
    matchUtilities({ tab: (value) => ({ "tab-size": value }) }, { values: theme("tabSize") });
    addVariant("optional", "&:optional");
    addComponents({
      ".btn": {
        padding: theme("spacing.4"),
        borderRadius: theme("borderRadius.lg"),
        "&:hover": { backgroundColor: theme("colors.blue.500") },
      },
    });
  },
  { theme: { tabSize: { 1: "1", 2: "2", 4: "4", 8: "8" } } },
);
