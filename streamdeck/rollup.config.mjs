import commonjs from "@rollup/plugin-commonjs";
import nodeResolve from "@rollup/plugin-node-resolve";
import terser from "@rollup/plugin-terser";
import typescript from "@rollup/plugin-typescript";

const watching = !!process.env.ROLLUP_WATCH;

export default {
  input: "src/plugin.ts",
  output: {
    file: "app.crystoleum.streamdeck.sdPlugin/bin/plugin.js",
    format: "es",
    sourcemap: watching,
  },
  plugins: [
    typescript({ noEmit: false, filterRoot: ".." }),
    nodeResolve({ browser: false, exportConditions: ["node"], preferBuiltins: true }),
    commonjs(),
    !watching && terser(),
    {
      name: "module-type",
      generateBundle() {
        this.emitFile({ type: "asset", fileName: "package.json", source: '{ "type": "module" }' });
      },
    },
  ],
};
