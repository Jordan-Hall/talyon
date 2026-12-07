using System.Linq;
using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Windows.Tests;

public class SavedSettingsTests
{
    private const string Stored = """{"account_risk_cap_pct":5,"default_rules":{"trailing":{"enabled":false,"distance_pips":20},"layering":{"enabled":false,"count":3,"mode":{"mode":"pips","spacing_pips":15}}},"signal_channels":[{"id":"a"}]}""";

    private static JsonObject Obj(string json) => (JsonObject)JsonNode.Parse(json)!;

    [Fact]
    public void PutsOnlyTheEditsOverANewerCopy()
    {
        var mine = new SavedSettings(Obj(Stored));
        Assert.False(mine.Edited);
        mine.Edit("account_risk_cap_pct", JsonValue.Create(3.0));
        mine.Edit("daily_target.enabled", JsonValue.Create(true));
        var newer = Obj(Stored.Replace("""[{"id":"a"}]""", """[{"id":"a"},{"id":"b"}]"""));
        var made = mine.Over(newer);
        Assert.True(JsonNode.DeepEquals(Obj(Stored.Replace("""[{"id":"a"}]""", """[{"id":"a"},{"id":"b"}],"daily_target":{"enabled":true}""").Replace("pct\":5", "pct\":3")), made), made.ToJsonString());
        mine.Saved(made);
        Assert.False(mine.Edited);
    }

    [Fact]
    public void ChoosingTheWayOfLayeringReplacesEditsInsideIt()
    {
        var mine = new SavedSettings(Obj(Stored));
        mine.Edit(SavedSettings.LayerMode + ".spacing_pips", JsonValue.Create(30));
        var way = SavedSettings.Sections(mine.Now).SelectMany(s => s.Settings).Single(s => s.Path == SavedSettings.LayerMode);
        Assert.Equal("pips", SavedSettings.Choice(mine.Now, way));
        mine.Edit(SavedSettings.LayerMode, SavedSettings.ChoiceValue(way, "with_trade"));
        mine.Edit(SavedSettings.LayerMode + ".lock_r", JsonValue.Create(0));
        Assert.True(JsonNode.DeepEquals(Obj("""{"mode":"with_trade","step_r":1,"max_adds":2,"require_protected":true,"lock_r":0}"""), SavedSettings.Value(mine.Now, SavedSettings.LayerMode)));
        var labels = SavedSettings.Sections(mine.Now).SelectMany(s => s.Settings).Select(s => s.Label).ToList();
        Assert.Contains("Keep at least (R, 0 = break-even)", labels);
        Assert.DoesNotContain("Spacing (pips)", labels);
    }

    [Theory]
    [InlineData("account_risk_cap_pct", "101")]
    [InlineData("account_risk_cap_pct", "-1")]
    [InlineData("account_risk_cap_pct", "null")]
    [InlineData("default_rules.trailing", """{"enabled":true,"distance_pips":0}""")]
    [InlineData("default_rules.layering", """{"enabled":true,"count":0,"mode":{"mode":"levels","min_gap_pips":10}}""")]
    [InlineData("default_rules.layering.count", "1.5")]
    [InlineData("default_rules.layering.mode", """{"mode":"with_trade","step_r":0}""")]
    [InlineData("daily_target", """{"enabled":true,"target_pct":0,"trail_pct":1}""")]
    public void SaysWhatToCorrect(string path, string value)
    {
        var mine = new SavedSettings(Obj(Stored));
        Assert.Null(mine.Problem(mine.Now));
        mine.Edit(path, JsonNode.Parse(value));
        Assert.NotNull(mine.Problem(mine.Now));
    }

    [Fact]
    public void ReadsTheHubsCopy()
    {
        var (version, settings) = HubClient.ReadConfig("""{"config":{"version":4,"settings":{"a":1},"rulebook":[]}}""");
        Assert.Equal(4, version);
        Assert.Equal("""{"a":1}""", settings.ToJsonString());
        Assert.Throws<HubError>(() => HubClient.ReadConfig("{}"));
    }
}
