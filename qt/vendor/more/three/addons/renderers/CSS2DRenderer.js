import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["renderers/CSS2DRenderer"];
export const CSS2DObject = lib.CSS2DObject;
export const CSS2DRenderer = lib.CSS2DRenderer;
