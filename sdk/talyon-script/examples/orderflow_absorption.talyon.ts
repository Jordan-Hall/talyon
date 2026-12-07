/// <reference path="../index.d.ts" />

// Order-flow absorption + book-imbalance breakout strategy (non-repainting)
param("z_len", 30, { min: 10, max: 200 });
param("imb_thresh", 0.25, { min: 0.05, max: 0.9 });

input("buy", orderflow.buy_volume);
input("sell", orderflow.sell_volume);
input("imb", orderflow.book_imbalance);

output("delta_z", histogram, lower);
output("fast_ema", line, overlay);
output("slow_ema", line, overlay);

function onBar(): void {
  let delta = buy - sell;
  let dz = nz(zscore(delta, z_len), 0.0);
  let fast = ema(close, 9);
  let slow = ema(close, 21);

  plot("delta_z", dz);
  plot("fast_ema", fast);
  plot("slow_ema", slow);

  if (fast > slow && dz > 1.5 && imb > imb_thresh) {
    signal.buy();
  } else if (fast < slow && dz < -1.5 && imb < -imb_thresh) {
    signal.sell();
  } else if (abs(dz) < 0.2) {
    signal.exit();
  }
}
