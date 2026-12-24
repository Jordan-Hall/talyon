using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>
/// Closes every trade, cancels every waiting order, then disarms. The engine's
/// own request for this disarms first, after which it refuses each close, so
/// the steps are taken here in the order that works: no new trades, cancel,
/// close, look at what is left, and disarm only once nothing is. A paper
/// account is not disarmed by its owner, so new trades stay paused there instead:
/// a strategy that is on must not open the next one straight away.
/// </summary>
public static class WayOut
{
    /// <param name="ask">Asks the account's engine; what it refuses or never answers is an exception.</param>
    /// <returns>Whether everything is closed, and what happened in words.</returns>
    public static async Task<(bool Done, string Words)> RunAsync(Func<HttpMethod, string, JsonNode?, Task<JsonNode?>> ask, Func<Exception, string> why, Func<int, Task>? pause = null, bool paper = false)
    {
        pause ??= ms => Task.Delay(ms);
        var troubles = new List<string>();
        async Task<JsonNode?> Try(HttpMethod method, string path, JsonNode? body, string what)
        {
            try { return await ask(method, path, body).ConfigureAwait(false); }
            catch (Exception e) { troubles.Add($"{what}: {why(e).TrimEnd('.')}"); return null; }
        }

        var was = await Try(HttpMethod.Get, "/execution", null, "Reading the account").ConfigureAwait(false);
        var paused = J.B(J.O(was, "account"), "paused");
        // A strategy must not open the next trade while the last ones close. If this fails, closing still goes ahead.
        await Try(HttpMethod.Post, "/execution/pause", new JsonObject { ["reason"] = "Closing everything" }, "Pausing new trades").ConfigureAwait(false);
        foreach (var (kind, what) in new[] { ("cancel_all_pending", "Cancelling orders"), ("close_all", "Closing trades") })
        {
            var answer = await Try(HttpMethod.Post, "/orders/batch", new JsonObject { ["kind"] = kind }, what).ConfigureAwait(false);
            foreach (var r in J.List(answer, "executed").Where(r => !J.B(r, "ok")))
                troubles.Add($"#{J.L(r, "ticket")}{(J.S(r, "error") is { Length: > 0 } e ? $": {e.TrimEnd('.')}" : " was not confirmed")}");
        }

        // What the account shows decides it, not what was answered: a lost answer may still have closed it.
        var (open, waiting) = (-1, -1);
        for (var i = 0; i < 8; i++)
        {
            if (i > 0) await pause(750).ConfigureAwait(false);
            try
            {
                if (await ask(HttpMethod.Get, "/state", null).ConfigureAwait(false) is not JsonObject s || s["positions"] is not JsonArray p || s["orders"] is not JsonArray o) continue;
                (open, waiting) = (p.Count, o.Count);
            }
            catch (Exception) { continue; }
            if (open == 0 && waiting == 0) break;
        }
        var because = troubles.Count > 0 ? $" {string.Join("; ", troubles.Distinct().Take(4))}." : "";
        if (open < 0) return (false, $"▲ The account could not be read, so it is not known whether everything closed. Look at your trades now.{because}");
        if (open > 0 || waiting > 0)
            return (false, $"▲ Still there: {open} open {(open == 1 ? "trade" : "trades")}, {waiting} waiting {(waiting == 1 ? "order" : "orders")}.{because} New trades are paused{(paper ? "" : " and the account stays armed")}, so you can close them again.");

        if (paper) return (true, "Every trade is closed and waiting orders are cancelled. New trades are paused. Resume them on Trades when you are ready.");
        try { await ask(HttpMethod.Post, "/disarm", new JsonObject()).ConfigureAwait(false); }
        catch (Exception e) { return (true, $"Every trade is closed and waiting orders are cancelled. ▲ The account is still armed: {why(e)} New trades are paused."); }
        // Left as it was found: arming it again later is not met by a pause nobody asked for.
        if (!paused) await Try(HttpMethod.Post, "/execution/resume", new JsonObject { ["acknowledge"] = true }, "").ConfigureAwait(false);
        return (true, "Every trade is closed, waiting orders are cancelled and the account is disarmed.");
    }
}
