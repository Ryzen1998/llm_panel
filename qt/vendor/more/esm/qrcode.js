if (!globalThis.QRCode) await __lpScript("/lib/qrcode.js");
const lib = globalThis.QRCode;
export default lib.default === undefined ? lib : lib.default;
export const CorrectLevel = lib.CorrectLevel;
export const create = lib.create;
export const toCanvas = lib.toCanvas;
export const toDataURL = lib.toDataURL;
export const toString = lib.toString;
