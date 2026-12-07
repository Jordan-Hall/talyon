import com.golddesk.mobile.trading.TradeMath as T

fun main() {
    var count = 0
    fun test(name: String, block: () -> Unit) { block(); count++; println("PASS $name") }
    fun fails(block: () -> Unit) { check(runCatching(block).isFailure) }
    fun near(a: Double, b: Double) { check(kotlin.math.abs(a - b) < 1e-8) { "$a != $b" } }
    val gold = T.Limits(0.01, 0.01, 0.01, 100.0)
    test("minimum lot partial stays visible but unavailable") { check(T.fraction(0.01, 50, gold) == null) }
    test("half two lots leaves broker minimum") { val p = T.fraction(0.02, 50, gold)!!; near(p.close, 0.01); near(p.remaining, 0.01) }
    test("50 percent of three steps never rounds up") { near(T.fraction(0.03, 50, gold)!!.close, 0.01) }
    test("fraction reflects actual close percent") { near(T.fraction(0.03, 50, gold)!!.actualPercent, 100.0 / 3) }
    test("fractional BTC lots") { near(T.fraction(0.007, 50, gold.copy(minimum = 0.001, step = 0.001))!!.close, 0.003) }
    test("custom partial") { near(T.split(0.08, 0.03, gold).remaining, 0.05) }
    test("full close cannot masquerade as partial") { fails { T.split(0.02, 0.02, gold) } }
    test("oversized partial rejected") { fails { T.split(0.02, 0.03, gold) } }
    test("zero partial rejected") { fails { T.split(0.02, 0.0, gold) } }
    test("non-grid partial rejected") { fails { T.split(0.04, 0.015, gold) } }
    test("invalid remainder rejected") { fails { T.split(0.035, 0.01, gold) } }
    test("invalid spec") { check(!T.valid(gold.copy(step = 0.0))) }
    test("NaN partial rejected") { fails { T.split(0.02, Double.NaN, gold) } }
    test("no millions-of-options allocation") { near(T.fraction(1e8, 50, gold.copy(maximum = 1e8))!!.close, 5e7) }
    test("decimal comma") { near(T.parse("2000,25"), 2000.25) }
    test("decimal dot") { near(T.parse(" 2000.25 "), 2000.25) }
    test("blank is not stop deletion") { fails { T.parse("") } }
    test("typo is not stop deletion") { fails { T.parse("oops") } }
    test("NaN not accepted") { fails { T.parse("NaN") } }
    test("scientific notation not accepted") { fails { T.parse("1e3") } }
    test("grouping not accepted") { fails { T.parse("2,000.25") } }
    test("positive required") { fails { T.parse("0") }; fails { T.parse("-5") } }
    test("explicit remove only") { near(T.price("", 0.01, removed = true), 0.0) }
    test("invalid text cannot remove protection") { fails { T.price("wrong", 0.01, removed = false) } }
    test("prices use actual tick") { fails { T.price("2000.1", 0.25, false) }; near(T.price("2000.25", 0.25, false), 2000.25) }
    test("no two-decimal volume formatting") { check(T.format(0.003) == "0.003") }
    test("buy breakeven") { val b=T.breakeven(true,2000.2,1990.0,2005.0,2005.2,gold);check(b.available);near(b.price,2000.2) }
    test("sell breakeven") { check(T.breakeven(false,2000.0,2010.0,1994.8,1995.0,gold).available) }
    test("buy stop never loosened") { check(!T.breakeven(true,2000.2,2001.0,2005.0,2005.2,gold).available) }
    test("sell stop never loosened") { check(!T.breakeven(false,2000.0,1999.0,1994.8,1995.0,gold).available) }
    test("losing position cannot move stop through market") { check(!T.breakeven(true,2000.2,1990.0,1999.0,1999.2,gold).available) }
    test("sell uses ask not bid") { check(!T.breakeven(false,2000.0,2010.0,1999.0,2000.2,gold).available) }
    test("broker stop distance enforced") { check(!T.breakeven(true,2000.2,1990.0,2000.5,2000.7,gold.copy(stopsDistance=1.0)).available) }
    test("freeze distance enforced") { check(!T.breakeven(true,2000.2,1990.0,2001.2,2001.4,gold.copy(freezeDistance=1.0)).available) }
    test("off-grid entry rounds favorably") { near(T.breakeven(true,2000.201,1990.0,2005.0,2005.2,gold).price,2000.21) }
    test("existing frozen protection cannot move") { check(!T.breakeven(true,2000.0,1999.5,2000.5,2000.7,gold.copy(freezeDistance=1.0)).available) }
    test("quote future drift bounded") { check(!T.fresh(10000, 16000, 60000));check(T.fresh(10000,11000,60000)) }
    test("stale quote rejected") { check(!T.fresh(100000,10000,60000)) }
    test("zero timestamp rejected") { check(!T.fresh(10000,0,60000)) }
    test("fresh quote accepted") { check(T.fresh(10000,9999,60000)) }
    println("$count TradeMath checks passed")
}
