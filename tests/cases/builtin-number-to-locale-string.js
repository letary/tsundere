// @engine: with no locale data, Number.prototype.toLocaleString gives toString's text, as an
// engine without Intl does (QuickJS); node formats by the machine's locale ("1,234.5" in en-US).
console.log((1234.5).toLocaleString(), (-0).toLocaleString(), (1e21).toLocaleString(), NaN.toLocaleString());
console.log([1234.5, -1].toLocaleString(), new Float64Array([0.5, 1e-7]).toLocaleString());
