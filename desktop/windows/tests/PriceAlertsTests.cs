using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

public class PriceAlertsTests
{
    private static List<PriceAlert> Two => PriceAlert.Read(JsonNode.Parse("""
    {"orderflow":true,"alerts":[
      {"id":"a","symbol":"XAUUSDm","trigger":{"type":"cross","level":2650.5,"direction":"up"},"side":"bid","repeat":"every","cooldown_ms":120000,"expires_ms":null,
       "note":"n","sound":"bell","paused":false,"version":3,"created_ms":1,"updated_ms":2,"status":"watching","fired_count":2,"last_fired_ms":5,"later":"kept"},
      {"id":"b","symbol":"EURUSD","trigger":{"type":"pct_move","pct":1.5,"window_ms":3600000,"direction":"either"},"status":"paused","paused":true},
      {"symbol":"no id"}]}
    """)).Alerts;

    [Fact]
    public void An_alert_reads_the_same_as_on_the_other_apps()
    {
        Assert.Equal(new[] { "XAUUSDM crosses up 2650.50", "EUR/USD moves 1.5% within 1 hour" }, Two.Select(a => a.Words(p => p.ToString("F2"))));
        Assert.Equal(new[] { "● Watching", "○ Paused" }, Two.Select(a => a.StatusWords));
    }

    [Fact]
    public void A_change_keeps_what_this_app_does_not_show_and_leaves_out_what_the_hub_sets()
    {
        var moved = Two[0].Moved(2700);
        Assert.Equal(2700, (double)moved["trigger"]!["level"]!);
        Assert.Equal("up", (string)moved["trigger"]!["direction"]!);
        Assert.Equal("kept", (string)moved["later"]!);
        Assert.False(moved.ContainsKey("version") || moved.ContainsKey("status") || moved.ContainsKey("fired_count"));
        Assert.True(JsonNode.DeepEquals(AlertForm.Of(Two[0]).ToDraft(), Two[0].Draft()));
    }

    [Fact]
    public void A_form_says_what_is_missing()
    {
        var f = new AlertForm("XAUUSD");
        Assert.Equal("Enter the price to watch.", f.Problem());
        Assert.Null((f with { Level = "2650,5" }).Problem());
        Assert.Equal("Order-flow alerts work on Bitcoin for now.", (f with { Kind = "orderflow" }).Problem());
        Assert.Equal("The webhook must be an https:// address.", (f with { Level = "1", Webhook = "http://x" }).Problem());
        Assert.Equal("Enter a move between 0 and 100%.", (f with { Kind = "pct_move", Percent = "101" }).Problem());
        Assert.Equal(60_000, (long)PriceAlert.At("XAUUSD", 2650)["cooldown_ms"]!);
    }
}
