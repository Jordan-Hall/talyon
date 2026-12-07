#ifndef GD_DETERMINISTIC_H
#define GD_DETERMINISTIC_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
#define GD_MODEL_ABI 1u
#define GD_MAX_PERIOD 256u
/* Times are closed-bar opening times in UTC seconds, strictly increasing. */
typedef struct { int64_t time; double open, high, low, close; } GdBar;
typedef struct {
    uint32_t abi, fast, slow, atr, breakout, efficiency;
    double trend_min_er, range_max_er, trend_separation_atr, range_z;
    double stop_atr, stop_distance;
} GdModel;
typedef struct {
    int32_t side; /* -1 sell, 0 no setup, +1 buy */
    int32_t reason; /* 0 none, 1 breakout, 2 pullback, 3 range rejection, 4 warmup */
    double atr, efficiency, raw_stop;
} GdDecision;
uint32_t gd_model_abi(void);
int gd_model_validate(const GdModel *cfg);
size_t gd_model_warmup(const GdModel *cfg);
int gd_model_evaluate(const GdBar *bars, size_t count, const GdModel *cfg, GdDecision *out);
/* 0=success; 1=below minimum without opt-in; negative=invalid inputs. */
int gd_size(double budget, double loss_per_lot, double minimum, double step,
            double maximum, int allow_minimum, double *volume);
/* The exception is an exact minimum lot, not permission to increase lot size. */
int gd_minimum_exception(double equity, double threshold, int enabled,
                         int currency_matches, int native_strategy,
                         double volume, double minimum);
#ifdef __cplusplus
}
#endif
#endif
