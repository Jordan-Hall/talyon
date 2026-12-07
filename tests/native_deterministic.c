#include "../crates/talyon-core/native/gd_deterministic.h"
#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    GdModel c = {1, 12, 48, 14, 20, 20, 0.35, 0.20, 0.25, 1.5, 2.0, 0.0};
    GdBar bars[260];
    GdDecision a, b;
    assert(gd_model_abi() == 1);
    assert(gd_model_validate(&c) == 0);
    assert(gd_model_evaluate(NULL, 0, &c, &a) == 0 && a.reason == 4);
    assert(gd_model_evaluate(NULL, 1, &c, &a) < 0);
    assert(gd_model_evaluate(bars, 260, &c, NULL) < 0);
    for (size_t n = 0; n <= 260; ++n) {
        for (size_t i = 0; i < n; ++i) {
            double p = 2000.0+i;
            bars[i] = (GdBar){(int64_t)i*900, p-0.1, p+0.2, p-0.2, p};
        }
        assert(gd_model_evaluate(bars, n, &c, &a) == 0);
        assert(gd_model_evaluate(bars, n, &c, &b) == 0);
        assert(memcmp(&a, &b, sizeof(a)) == 0);
        if (n >= gd_model_warmup(&c)) assert(a.side == 1 && a.reason == 1);
    }
    for (uint32_t period = 2; period <= 256; ++period) {
        c.slow = period;
        c.fast = 2;
        int status = gd_model_validate(&c);
        if (status == 0) assert(gd_model_evaluate(bars, 260, &c, &a) == 0);
    }
    double lot;
    assert(gd_size(0.5, 1000, 0.01, 0.01, 100, 0, &lot) == 1);
    assert(gd_size(0.5, 1000, 0.01, 0.01, 100, 1, &lot) == 0 && lot == 0.01);
    assert(gd_size(NAN, 1000, 0.01, 0.01, 100, 1, &lot) < 0);
    assert(gd_minimum_exception(749.99, 750, 1, 1, 1, 0.01, 0.01));
    assert(!gd_minimum_exception(750, 750, 1, 1, 1, 0.01, 0.01));
    assert(!gd_minimum_exception(100, 750, 1, 1, 1, 0.02, 0.01));
    puts("native deterministic boundary and memory checks passed");
    return 0;
}
