import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["postprocessing/Pass"];
export const Pass = lib.Pass;
export const FullScreenQuad = lib.FullScreenQuad;
