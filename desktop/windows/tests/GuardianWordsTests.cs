using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class GuardianWordsTests
{
    private static string Pounds(double v) => $"£{v:0}";

    [Fact]
    public void A_limit_that_is_off_says_so_instead_of_an_amount()
    {
        var status = JsonNode.Parse("""{"daily_loss_used_pct":40,"daily_buffer_cash":600,"total_dd_used_pct":0,"total_buffer_cash":null}""");
        Assert.Equal("40.0%, £600 left", GuardianWords.Used(status, "daily_loss_used_pct", "daily_buffer_cash", Pounds));
        Assert.Equal("No limit set", GuardianWords.Used(status, "total_dd_used_pct", "total_buffer_cash", Pounds));
    }

    [Fact]
    public void A_limit_that_is_used_up_still_shows_nothing_left() =>
        Assert.Equal("100.0%, £0 left", GuardianWords.Used(JsonNode.Parse("""{"u":100,"l":0}"""), "u", "l", Pounds));

    [Theory]
    [InlineData("100,000", 100000.0)]
    [InlineData(" 5000.50 ", 5000.5)]
    [InlineData("0", null)]
    [InlineData("-5", null)]
    [InlineData("", null)]
    [InlineData("1e999", null)]
    [InlineData("ten", null)]
    public void A_starting_balance_is_a_number_above_zero(string typed, double? wanted) => Assert.Equal(wanted, GuardianWords.Balance(typed));

    [Fact]
    public void An_unknown_starting_balance_is_blank()
    {
        Assert.Equal("", GuardianWords.Saved(JsonNode.Parse("""{"initial_balance":0}""")));
        Assert.Equal("100000.00", GuardianWords.Saved(JsonNode.Parse("""{"initial_balance":100000}""")));
    }
}
