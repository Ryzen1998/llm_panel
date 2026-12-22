if (!globalThis.lpCva) await __lpScript("/lib/cva.js");
const lib = globalThis.lpCva;
export default lib.default === undefined ? lib : lib.default;
export const cva = lib.cva;
export const cx = lib.cx;
