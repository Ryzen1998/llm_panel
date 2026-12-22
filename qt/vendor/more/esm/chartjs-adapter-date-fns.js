import "/lib/esm/chart.js";
if (!globalThis.lpChartDates) await __lpScript("/lib/chartjs-adapter-date-fns.js");
const lib = globalThis.lpChartDates;
export default lib;
