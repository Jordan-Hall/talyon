using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace Kedge.Desktop.Windows.Core;

/// <summary>Turns bytes into bytes only this Windows user on this PC can read back.</summary>
public interface ISecretProtector
{
    byte[] Protect(byte[] plain);
    byte[] Unprotect(byte[] sealedBytes);
}

/// <summary>Windows data protection (DPAPI) for the current user: another user or another PC cannot open it.</summary>
public sealed class DpapiProtector : ISecretProtector
{
    // Not a secret: it only keeps this app's blobs apart from other apps' DPAPI blobs.
    private static readonly byte[] Purpose = Encoding.UTF8.GetBytes("KedgeDesktop.secrets.v1");

    public byte[] Protect(byte[] plain) => ProtectedData.Protect(plain, Purpose, DataProtectionScope.CurrentUser);

    public byte[] Unprotect(byte[] sealedBytes) => ProtectedData.Unprotect(sealedBytes, Purpose, DataProtectionScope.CurrentUser);
}

/// <summary>
/// Where MT5 passwords are kept: one protected file per account, on this PC
/// only. Nothing else in the app writes a password to disk, and nothing sends
/// one anywhere but to the engine running inside this app.
/// </summary>
public sealed class AccountVault
{
    private static readonly Regex SafeId = new("^[A-Za-z0-9_-]{1,80}$", RegexOptions.CultureInvariant);
    private readonly string _directory;
    private readonly ISecretProtector _protector;

    public AccountVault(string directory, ISecretProtector protector)
    {
        _directory = directory;
        _protector = protector;
    }

    private string PathFor(string accountId)
    {
        if (!SafeId.IsMatch(accountId)) throw new ArgumentException("Invalid account id");
        return Path.Combine(_directory, accountId + ".bin");
    }

    public void SavePassword(string accountId, string password)
    {
        var path = PathFor(accountId);
        Directory.CreateDirectory(_directory);
        SealedFile.Write(path, _protector.Protect(Encoding.UTF8.GetBytes(password)));
    }

    /// <summary>The saved password, or null when there is none or the file cannot be opened by this user.</summary>
    public string? LoadPassword(string accountId)
    {
        var path = PathFor(accountId);
        return SealedFile.Read(path, _protector) is { } bytes ? Encoding.UTF8.GetString(bytes) : null;
    }

    public void Delete(string accountId)
    {
        var path = PathFor(accountId);
        if (File.Exists(path)) File.Delete(path);
    }
}

/// <summary>The brand session's refresh token, in one protected file.</summary>
public sealed class HubTokenFileStore : IHubTokenStore
{
    private readonly string _path;
    private readonly ISecretProtector _protector;
    private readonly object _lock = new();

    public HubTokenFileStore(string path, ISecretProtector protector)
    {
        _path = path;
        _protector = protector;
    }

    public StoredSession? Load()
    {
        lock (_lock)
        {
            if (SealedFile.Read(_path, _protector) is not { } bytes) return null;
            try
            {
                var session = JsonSerializer.Deserialize<StoredSession>(bytes);
                return session is null || string.IsNullOrEmpty(session.RefreshToken) ? null : session;
            }
            catch (JsonException)
            {
                return null;
            }
        }
    }

    public void Save(StoredSession session)
    {
        lock (_lock)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(_path)!);
            SealedFile.Write(_path, _protector.Protect(JsonSerializer.SerializeToUtf8Bytes(session)));
        }
    }

    public void Clear()
    {
        lock (_lock)
        {
            if (File.Exists(_path)) File.Delete(_path);
        }
    }
}

internal static class SealedFile
{
    /// <summary>Written whole or not at all: only protected bytes ever reach the disk.</summary>
    public static void Write(string path, byte[] sealedBytes)
    {
        var temp = path + ".tmp";
        File.WriteAllBytes(temp, sealedBytes);
        File.Move(temp, path, overwrite: true);
    }

    public static byte[]? Read(string path, ISecretProtector protector)
    {
        try
        {
            return File.Exists(path) ? protector.Unprotect(File.ReadAllBytes(path)) : null;
        }
        catch (Exception e) when (e is CryptographicException or IOException or UnauthorizedAccessException)
        {
            return null;
        }
    }
}

/// <summary>
/// Takes secrets out of text before it is logged or shown. Every password
/// typed in the app is added here first; a line that would have carried it,
/// plainly or written as JSON, a URL or base64, carries "[hidden]" instead.
/// </summary>
public sealed class SecretScrubber
{
    public const string Hidden = "[hidden]";
    private readonly object _lock = new();
    private readonly HashSet<string> _forms = new(StringComparer.Ordinal);
    private string[] _ordered = Array.Empty<string>();

    public void Add(string? secret)
    {
        if (string.IsNullOrEmpty(secret)) return;
        var bytes = Encoding.UTF8.GetBytes(secret);
        var forms = new[]
        {
            secret,
            JsonSerializer.Serialize(secret)[1..^1],
            JsonSerializer.Serialize(secret, ConnectionConfig.Plain)[1..^1],
            Uri.EscapeDataString(secret),
            System.Net.WebUtility.UrlEncode(secret),
            Convert.ToBase64String(bytes),
            Convert.ToHexString(bytes),
            Convert.ToHexString(bytes).ToLowerInvariant(),
        };
        lock (_lock)
        {
            foreach (var form in forms)
            {
                if (!string.IsNullOrEmpty(form)) _forms.Add(form);
            }
            // Longest first, so a longer written form is never left half replaced.
            _ordered = _forms.OrderByDescending(f => f.Length).ToArray();
        }
    }

    public string Clean(string? text)
    {
        if (string.IsNullOrEmpty(text)) return text ?? "";
        var forms = _ordered;
        foreach (var form in forms)
        {
            if (text.Contains(form, StringComparison.Ordinal)) text = text.Replace(form, Hidden, StringComparison.Ordinal);
        }
        return text;
    }
}

/// <summary>
/// The diagnosis log for connecting: which account, how far it got, and why it
/// failed. Every line goes through the <see cref="Scrubber"/>, so a password
/// cannot be written even when a failure message quotes one.
/// </summary>
public sealed class ConnectLog
{
    private readonly Action<string> _sink;

    public ConnectLog(Action<string> sink, SecretScrubber? scrubber = null)
    {
        _sink = sink;
        Scrubber = scrubber ?? new SecretScrubber();
    }

    public SecretScrubber Scrubber { get; }

    /// <summary>One line: the time, what happened, whether it worked, its fields and the error.</summary>
    public void Report(string name, bool ok, IReadOnlyDictionary<string, string>? fields = null, string? error = null)
    {
        var line = new StringBuilder();
        line.Append(DateTimeOffset.UtcNow.ToString("yyyy-MM-ddTHH:mm:ss.fffZ", System.Globalization.CultureInfo.InvariantCulture));
        line.Append(' ').Append(name).Append(" ok=").Append(ok ? "true" : "false");
        if (fields is not null)
        {
            // Scrubbed before it is shortened or requoted: a cut or requoted secret would no longer match.
            foreach (var (key, value) in fields) line.Append(' ').Append(key).Append('=').Append(OneLine(Scrubber.Clean(value)));
        }
        if (!string.IsNullOrEmpty(error)) line.Append(" error=").Append(OneLine(Scrubber.Clean(error)));
        try
        {
            _sink(Scrubber.Clean(line.ToString()));
        }
        catch (Exception)
        {
            // A log that cannot be written never stops a connection.
        }
    }

    private static string OneLine(string value)
    {
        var flat = value.Replace('\r', ' ').Replace('\n', ' ');
        if (flat.Length > 600) flat = flat[..600] + "…";
        return flat.Contains(' ') ? "\"" + flat.Replace("\"", "'") + "\"" : flat;
    }
}
