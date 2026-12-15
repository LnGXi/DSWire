/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  theme: {
    extend: {
      colors: {
        chassis: {
          950: "#090A0C",
          900: "#0E1014",
          850: "#14171D",
          800: "#1A1E26",
          700: "#252B36",
        },
        signal: {
          orange: "#FF5A1F",
          amber: "#F59E0B",
          emerald: "#10B981",
          cyan: "#38BDF8",
          red: "#EF4444",
        },
      },
      fontFamily: {
        sans: [
          "Inter",
          "SF Pro Display",
          "-apple-system",
          "BlinkMacSystemFont",
          "Segoe UI",
          "Microsoft YaHei UI",
          "sans-serif",
        ],
        mono: [
          "JetBrains Mono",
          "SF Mono",
          "Cascadia Mono",
          "Consolas",
          "monospace",
        ],
      },
    },
  },
  plugins: [],
};
