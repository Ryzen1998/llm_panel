import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["renderers/CSS3DRenderer"];
export const CSS3DObject = lib.CSS3DObject;
export const CSS3DSprite = lib.CSS3DSprite;
export const CSS3DRenderer = lib.CSS3DRenderer;
