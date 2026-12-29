import plugin from "tailwindcss/plugin";

export default plugin.withOptions(
  (options = {}) =>
    ({ addUtilities, matchVariant }) => {
      const prefix = options.prefix ?? "nice";
      addUtilities({ [`.${prefix}-border`]: { border: `${options.size ?? 1}px dashed currentColor` } });
      matchVariant("nth", (value) => `&:nth-child(${value})`, { values: { 1: "1", 2: "2", odd: "odd" } });
    },
  () => ({ theme: { extend: { colors: { brand: "#0e7490" } } } }),
);
