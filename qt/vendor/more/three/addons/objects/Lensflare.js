import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["objects/Lensflare"];
export const Lensflare = lib.Lensflare;
export const LensflareElement = lib.LensflareElement;
