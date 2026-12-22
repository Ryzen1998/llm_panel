import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["loaders/FontLoader"];
export const FontLoader = lib.FontLoader;
export const Font = lib.Font;
