const colors = require("tailwindcss/colors");
const defaultTheme = require("tailwindcss/defaultTheme");

module.exports = {
  theme: {
    extend: {
      colors: { primary: colors.indigo, accent: "#f97316" },
      fontFamily: { display: ["Inter", ...defaultTheme.fontFamily.sans] },
      spacing: { 18: "4.5rem" },
    },
  },
  plugins: [
    function ({ addBase, theme }) {
      addBase({ h1: { fontSize: theme("fontSize.2xl") } });
    },
  ],
};
