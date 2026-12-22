import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["loaders/OBJLoader"];
export const OBJLoader = lib.OBJLoader;
