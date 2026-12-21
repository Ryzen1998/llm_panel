import QtQuick

// How one of the coding agent's numbers is written and read back. The engine stores a count as it
// is, a time in ms and a size in bytes (`unit`: "" | "ms" | "bytes"); a field shows "10", "60 s",
// "64 KB". Nothing here keeps state.
QtObject {
    id: words

    // a number with three decimals at most and no zeros at its end: 1.5, 64, 1234.567
    function plain(n: real): string {
        return String(Math.round(n * 1000) / 1000);
    }

    // "KB" or "MB": megabytes once a size is a million bytes and comes out with two decimals at most
    function sizeUnit(bytes: real): string {
        return bytes >= 1000000 && bytes % 10000 === 0 ? "MB" : "KB";
    }

    // what a stored number looks like: 60000 ms is "60 s", 64000 bytes "64 KB", a count itself.
    // Nothing for a value that isn't set.
    function shown(value: var, unit: string): string {
        if (value === undefined || value === null || value === "" || isNaN(Number(value)))
            return "";
        const n = Number(value);
        if (unit === "ms")
            return words.plain(n / 1000) + " s";
        if (unit === "bytes")
            return words.sizeUnit(n) === "MB" ? words.plain(n / 1000000) + " MB" : words.plain(n / 1000) + " KB";
        return String(n);
    }

    // What was typed, as the number the engine stores; NaN if it isn't one. A time is whole
    // seconds, with or without "s". A size takes KB or MB after it ("2 mb", "0.5 MB", "640k");
    // without a unit it keeps the unit that `was` (the value before) is shown in.
    function read(text: string, unit: string, was: var): real {
        const t = text.trim().toLowerCase().replace(",", ".");
        if (unit === "ms") {
            const s = /^(\d+)\s*(s|sec|secs|second|seconds)?$/.exec(t);
            return s ? Number(s[1]) * 1000 : NaN;
        }
        if (unit === "bytes") {
            const b = /^(\d+(?:\.\d+)?)\s*(b|bytes?|k|kb|m|mb)?$/.exec(t);
            if (!b)
                return NaN;
            const named = b[2] === undefined ? (words.sizeUnit(Number(was)) === "MB" ? "m" : "k") : b[2].charAt(0);
            return Math.round(Number(b[1]) * (named === "m" ? 1000000 : named === "k" ? 1000 : 1));
        }
        return /^-?\d+$/.test(t) ? Number(t) : NaN;
    }

    function has(limit: var): bool {
        return limit !== undefined && limit !== null && limit !== "" && !isNaN(Number(limit));
    }

    // the least and the most a field takes, in what it stores. A time is whole seconds, so its
    // least is a second and its most is cut to one.
    function least(unit: string, min: var): real {
        const lo = words.has(min) ? Number(min) : NaN;
        if (unit === "ms")
            return isNaN(lo) ? 1000 : Math.max(1000, Math.ceil(lo / 1000) * 1000);
        if (unit === "bytes")
            return isNaN(lo) ? 1 : Math.max(1, lo);
        return lo;
    }

    function most(unit: string, max: var): real {
        const hi = words.has(max) ? Number(max) : NaN;
        return unit === "ms" && !isNaN(hi) ? Math.floor(hi / 1000) * 1000 : hi;
    }

    // "" when the engine would take `stored`; else what fits, in words
    function refusal(stored: real, unit: string, min: var, max: var): string {
        const lo = words.least(unit, min);
        const hi = words.most(unit, max);
        if (!isNaN(stored) && (isNaN(lo) || stored >= lo) && (isNaN(hi) || stored <= hi))
            return "";
        if (unit === "ms")
            return isNaN(hi) ? qsTr("Whole seconds, %1 or more.").arg(lo / 1000) : qsTr("Whole seconds, from %1 to %2.").arg(lo / 1000).arg(hi / 1000);
        if (unit === "bytes")
            return !isNaN(stored) && !isNaN(hi) && stored > hi ? qsTr("At most %1.").arg(words.shown(hi, unit)) : qsTr("A size, like 64 KB or 2 MB.");
        if (!isNaN(lo) && !isNaN(hi))
            return qsTr("A whole number from %1 to %2.").arg(lo).arg(hi);
        if (!isNaN(lo))
            return qsTr("A whole number, %1 or more.").arg(lo);
        return isNaN(hi) ? qsTr("A whole number.") : qsTr("A whole number up to %1.").arg(hi);
    }

    // the sentence after a hint for a limit nobody could guess: only a most gets one
    function ceiling(unit: string, max: var): string {
        const hi = words.most(unit, max);
        return isNaN(hi) ? "" : qsTr("At most %1.").arg(words.shown(hi, unit));
    }
}
