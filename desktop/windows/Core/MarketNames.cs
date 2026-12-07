namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// Plain names for the markets on the public feed (docs/UX_GUIDE.md: market
/// names in sentences, the broker symbol as secondary text).
/// </summary>
public static class MarketNames
{
    /// <summary>"Gold" for XAUUSD, "EUR/USD" for a currency pair, the symbol itself when unknown.</summary>
    public static string Friendly(string symbol)
    {
        var s = symbol.Trim().ToUpperInvariant();
        return s switch
        {
            "XAUUSD" or "GOLD" => "Gold",
            "XAGUSD" => "Silver",
            "BTCUSD" => "Bitcoin",
            "ETHUSD" => "Ethereum",
            "US30" => "Dow Jones 30",
            "NAS100" => "Nasdaq 100",
            "SPX500" or "SP500" => "S&P 500",
            "GER40" => "Germany 40",
            "USOIL" => "US crude oil",
            "DXY" => "Dollar index",
            _ => s.Length == 6 && s.All(char.IsLetter) ? $"{s[..3]}/{s[3..]}" : s,
        };
    }

    /// <summary>"Gold · XAUUSD"; just the symbol when it has no plainer name.</summary>
    public static string WithSymbol(string symbol)
    {
        var s = symbol.Trim().ToUpperInvariant();
        var name = Friendly(s);
        return name == s ? s : $"{name} · {s}";
    }
}
