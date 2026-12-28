using System.Text.Json.Nodes;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Windows.Tests;

public sealed class UnfinishedOrderTests
{
    [Fact]
    public void ReadsWhatIsInPlaceAndWhatIsNot()
    {
        var s = EngineSnapshot.Parse("""{"login":7,"unfinished":[{"id":"p","title":"Partly in place","in_place":["one"],"missing":["two"],"finish":null,"finish_note":"wait","cancel":"Leave it","cancel_note":"n"}]}""");
        var u = Assert.Single(s!.Unfinished);
        Assert.Equal(("one", "two", "Leave it"), (u.InPlace[0], u.Missing[0], u.Cancel));
        Assert.Null(u.Finish);
        Assert.Empty(EngineSnapshot.Parse("""{"login":7}""")!.Unfinished);
    }

    [Fact]
    public void SaysDoneOnlyWhenItIsWhole()
    {
        Assert.Equal("Done. Everything is in place.", UnfinishedOrder.Came(JsonNode.Parse("""{"ok":true}""")));
        Assert.Equal("Still not finished. No money.", UnfinishedOrder.Came(JsonNode.Parse("""{"ok":false,"stopped":"No money."}""")));
        Assert.Equal("Still not finished. Its partial closes are not set.", UnfinishedOrder.Came(JsonNode.Parse("""{"ok":false,"stopped":null,"missing":["Its partial closes are not set"]}""")));
    }

    [Fact]
    public void APercentageIsMeasuredFromTheStartCarriedOverMoneyPaidIn()
    {
        Assert.Equal(20_500, EngineSnapshot.Parse("""{"login":7,"today":{"start_equity":20000,"share_start":20500}}""")!.Today!.ForPercent);
        Assert.Equal(20_000, EngineSnapshot.Parse("""{"login":7,"today":{"start_equity":20000}}""")!.Today!.ForPercent);
    }
}
