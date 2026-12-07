/// <reference path="../index.d.ts" />

// Aggregated CVD with dynamic rolling standard-deviation bands
param("band_len", 60, { min: 10, max: 500, description: "Bars in the volatility band" });

input("close", ohlcv.close);
input("buy", orderflow.buy_volume);
input("sell", orderflow.sell_volume);

output("cvd", line, lower);
output("upper_band", line, lower);
output("lower_band", line, lower);

let cvd: f64 = 0.0;

function onBar(): void {
  cvd += buy - sell;
  let width = nz(stdev(cvd, band_len), 0.0);
  plot("cvd", cvd);
  plot("upper_band", cvd + width);
  plot("lower_band", cvd - width);
}
