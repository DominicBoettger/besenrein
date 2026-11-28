module.exports = {
  plugins: {
    tailwindcss: {
      content: ["./src/**/*.tsx"],
      corePlugins: { preflight: false },
    },
    autoprefixer: {},
  },
};
