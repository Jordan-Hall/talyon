using System.Text.Json;
using System.Text.Json.Nodes;

namespace Kedge.Desktop.Windows.Core;

/// <summary>Reads the hub's and the engine's answers without trusting their shape: what is missing or of another kind is blank.</summary>
public static class J
{
    public static string S(JsonNode? n, string key) => n is JsonObject o ? S(o[key]) : "";
    public static string S(JsonNode? n) => n is JsonValue v
        ? v.GetValueKind() switch { JsonValueKind.String => v.GetValue<string>(), JsonValueKind.Number => v.ToJsonString(), _ => "" } : "";

    public static double? N(JsonNode? n, string key) => n is JsonObject o ? ChartBox.Num(o[key]) : null;
    public static double D(JsonNode? n, string key) => N(n, key) ?? 0;
    public static long L(JsonNode? n, string key) => N(n, key) is { } v && Math.Abs(v) < 9e18 ? (long)v : 0;
    public static bool B(JsonNode? n, string key, bool missing = false) => n is JsonObject o && o[key] is JsonValue v && v.GetValueKind() is JsonValueKind.True or JsonValueKind.False
        ? ((JsonObject)n)[key]!.GetValueKind() == JsonValueKind.True : missing;

    public static JsonObject? O(JsonNode? n, string key) => (n as JsonObject)?[key] as JsonObject;
    public static List<JsonObject> List(JsonNode? n, string key) => List((n as JsonObject)?[key]);
    public static List<JsonObject> List(JsonNode? n) => (n as JsonArray)?.OfType<JsonObject>().ToList() ?? new();
    public static List<string> Words(JsonNode? n, string key) => ((n as JsonObject)?[key] as JsonArray)?.Select(S).Where(s => s.Length > 0).ToList() ?? new();
    public static List<double> Numbers(JsonNode? n, string key) => ((n as JsonObject)?[key] as JsonArray)?.Select(x => ChartBox.Num(x)).OfType<double>().ToList() ?? new();
}
