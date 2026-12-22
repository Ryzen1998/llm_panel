import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["postprocessing/FilmPass"];
export const FilmPass = lib.FilmPass;
