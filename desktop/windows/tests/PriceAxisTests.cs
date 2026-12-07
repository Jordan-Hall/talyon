using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// The desktop price axis is held to the same numbers as the Android one
/// (ChartStateTest, AxisStepsTest, PriceTicksTest) and the web port
/// (web/src/chart/priceAxis.test.ts). Change them together or not at all.
public class PriceAxisTests
{
    private static string[] Texts(IEnumerable<AxisTick> ticks) => ticks.Select(t => t.Text).ToArray();

    [Theory]
    [InlineData(6.0, 6, 1.0)]
    [InlineData(3.0, 6, 0.5)]
    [InlineData(100.0, 6, 20.0)]
    [InlineData(3000.0, 6, 500.0)]
    [InlineData(3250.0, 12, 300.0)]
    public void NiceStep_picks_the_same_steps_as_Android(double range, int lines, double expected) =>
        Assert.Equal(expected, PriceAxis.NiceStep(range, lines), 9);

    [Fact]
    public void NiceStep_never_divides_by_zero()
    {
        Assert.Equal(1, PriceAxis.NiceStep(0.0, 6));
        Assert.Equal(1, PriceAxis.NiceStep(-5.0, 6));
        Assert.True(PriceAxis.NiceStep(100.0, 0) > 0);
    }

    [Theory]
    [InlineData(5.0, 0)]
    [InlineData(1.5, 1)]
    [InlineData(2.5, 1)]
    [InlineData(0.25, 2)]
    [InlineData(0.005, 3)]
    public void DecimalsFor_keeps_a_decimal_for_fractional_steps(double step, int expected) =>
        Assert.Equal(expected, PriceAxis.DecimalsFor(step));

    [Fact]
    public void A_gold_window_has_labels_on_a_round_step()
    {
        Assert.Equal(
            new[] { "4210.00", "4220.00", "4230.00", "4240.00", "4250.00", "4260.00", "4270.00", "4280.00", "4290.00", "4300.00", "4310.00" },
            Texts(PriceAxis.Ticks(4210.0, 4310.0, 10, 2)));
    }

    [Fact]
    public void The_digits_of_the_market_are_kept_on_a_whole_number_step()
    {
        Assert.Equal(
            new[] { "4290.00", "4292.00", "4294.00", "4296.00", "4298.00", "4300.00" },
            Texts(PriceAxis.Ticks(4290.0, 4300.0, 6, 2)));
    }

    [Fact]
    public void A_five_digit_market_keeps_its_decimals()
    {
        Assert.Equal(
            new[] { "1.20000", "1.20200", "1.20400", "1.20600", "1.20800", "1.21000" },
            Texts(PriceAxis.Ticks(1.2, 1.21, 6, 5)));
    }

    [Fact]
    public void No_float_dust_in_the_labels()
    {
        Assert.Equal(
            new[] { "0.0", "0.1", "0.2", "0.3", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9", "1.0" },
            Texts(PriceAxis.Ticks(0.0, 1.0, 12, 1)));
    }

    [Fact]
    public void A_degenerate_window_is_empty()
    {
        Assert.Empty(PriceAxis.Ticks(100.0, 100.0, 8, 2));
        Assert.Empty(PriceAxis.Ticks(100.0, 50.0, 8, 2));
        Assert.Empty(PriceAxis.Ticks(0.0, 100.0, 0, 2));
        Assert.Empty(PriceAxis.Ticks(double.NaN, 100.0, 8, 2));
    }

    [Theory]
    [InlineData(496, 15.75, 24)]
    [InlineData(300, 15.75, 19)]
    [InlineData(100, 15.75, 6)]
    [InlineData(30, 15.75, 3)]
    [InlineData(0, 15.75, 3)]
    [InlineData(300, 0, 3)]
    public void WantedLabels_is_one_per_line_and_a_half_between_3_and_24(double plot, double line, int expected) =>
        Assert.Equal(expected, PriceAxis.WantedLabels(plot, line));

    [Fact]
    public void FormatPrice_prints_exactly_the_digits_of_the_market()
    {
        Assert.Equal("4293.19", PriceAxis.FormatPrice(4293.19, 2));
        Assert.Equal("4293.00", PriceAxis.FormatPrice(4293, 2));
        Assert.Equal("1.09384", PriceAxis.FormatPrice(1.09384, 5));
        Assert.Equal("—", PriceAxis.FormatPrice(double.NaN, 2));
    }

    [Fact]
    public void FallbackDigits_reads_the_decimals_the_feed_sends()
    {
        Assert.Equal(2, PriceAxis.FallbackDigits(new[] { 3644.96, 3651.33, 3643.2 }));
        Assert.Equal(5, PriceAxis.FallbackDigits(new[] { 1.09384, 1.0938 }));
        Assert.Equal(3, PriceAxis.FallbackDigits(new[] { 159.475 }));
        // Float dust is capped, and nothing readable falls back on a safe default.
        Assert.Equal(5, PriceAxis.FallbackDigits(new[] { 208.90449999999998 }));
        Assert.Equal(2, PriceAxis.FallbackDigits(Array.Empty<double>()));
    }

    [Theory]
    [InlineData(3668.5, 2)]
    [InlineData(159.475, 3)]
    [InlineData(1.09384, 5)]
    public void DigitsBySize_is_the_last_resort_for_a_price_list(double price, int digits) =>
        Assert.Equal(digits, PriceAxis.DigitsBySize(price));

    /// The public feed sends some index prices with float dust (26757.19922): a
    /// big price never needs more decimals than its size allows.
    [Fact]
    public void FeedDigits_reads_the_decimals_but_never_more_than_the_size_of_the_price_allows()
    {
        Assert.Equal(2, PriceAxis.FeedDigits(new[] { 3644.96, 3651.33 }));
        Assert.Equal(2, PriceAxis.FeedDigits(new[] { 26757.19922, 26166.86914 }));
        Assert.Equal(1, PriceAxis.FeedDigits(new[] { 50773.9, 50775.5 }));
        Assert.Equal(3, PriceAxis.FeedDigits(new[] { 159.475, 159.4825 }));
        Assert.Equal(5, PriceAxis.FeedDigits(new[] { 1.09384, 1.0938 }));
        Assert.Equal(2, PriceAxis.FeedDigits(new[] { 71.25, 70.9 }));
        Assert.Equal(2, PriceAxis.FeedDigits(Array.Empty<double>()));
    }
}
