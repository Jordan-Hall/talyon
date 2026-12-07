using System.Net;
using System.Net.Http.Headers;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using Kedge.Desktop.Windows.Core;
using Xunit;

namespace Kedge.Desktop.Tests;

/// <summary>
/// The real engine library (NativeBin\gd_desktop_ffi.dll), started with the
/// config the app builds. No broker is involved: the made-up account points at
/// a closed port on this PC. When the library has not been built, the test
/// has nothing to check and passes.
/// </summary>
public class EngineLibraryTests : IDisposable
{
    private const string Password = "Zq7!example-pass-word";
    private readonly string _root = Path.Combine(Path.GetTempPath(), "kedge-engine-test-" + Guid.NewGuid().ToString("N"));

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern int gd_desktop_start([MarshalAs(UnmanagedType.LPUTF8Str)] string configJson);

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern void gd_desktop_stop();

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr gd_desktop_last_error();

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern void gd_desktop_string_free(IntPtr text);

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr gd_desktop_study_catalogue();

    [DllImport("talyon_desktop_ffi", CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr gd_desktop_compute_studies([MarshalAs(UnmanagedType.LPUTF8Str)] string request);

    private static readonly string? Library = FindLibrary();

    static EngineLibraryTests()
    {
        NativeLibrary.SetDllImportResolver(typeof(EngineLibraryTests).Assembly, (name, _, _) =>
            name == "talyon_desktop_ffi" && Library is not null ? NativeLibrary.Load(Library) : IntPtr.Zero);
    }

    private static string? FindLibrary()
    {
        for (var dir = new DirectoryInfo(AppContext.BaseDirectory); dir is not null; dir = dir.Parent)
        {
            var candidate = Path.Combine(dir.FullName, "NativeBin", "talyon_desktop_ffi.dll");
            if (File.Exists(candidate)) return candidate;
        }
        return null;
    }

    private static string Taken(IntPtr text)
    {
        var s = Marshal.PtrToStringUTF8(text) ?? "";
        gd_desktop_string_free(text);
        return s;
    }

    [Fact]
    public void Every_listed_study_is_drawn_with_one_value_a_candle()
    {
        if (Library is null) return;
        var listed = EngineStudies.ReadCatalogue(Taken(gd_desktop_study_catalogue()));
        Assert.True(listed.Count > 20);
        var bars = Enumerable.Range(0, 300)
            .Select(i => new Bar(i * 3600L, 100 + Math.Sin(i), 102 + Math.Sin(i), 98, 100 + Math.Cos(i), 10 + i % 7)).ToList();
        var drawn = EngineStudies.Read(Taken(gd_desktop_compute_studies(EngineStudies.Request(bars, listed.Select(s => s.Key)))));
        Assert.Equal(listed.Select(s => s.Key), drawn.Select(s => s.Key));
        Assert.All(drawn, s => Assert.All(s.Lines, l => Assert.Equal(bars.Count, l.Length)));
        Assert.Contains(drawn, s => s.Boxes.Count > 0);
        Assert.Equal(listed.Where(s => s.OwnPane).Select(s => s.Key), drawn.Where(s => s.OwnPane).Select(s => s.Key));
    }

    public void Dispose()
    {
        if (Library is not null) gd_desktop_stop();
        try
        {
            if (Directory.Exists(_root)) Directory.Delete(_root, recursive: true);
        }
        catch (IOException)
        {
            // The engine's files can stay locked for a moment after it stops; the temp folder is cleaned by Windows.
        }
    }

    private static string LastError()
    {
        var p = gd_desktop_last_error();
        if (p == IntPtr.Zero) return "";
        try { return Marshal.PtrToStringUTF8(p) ?? ""; }
        finally { gd_desktop_string_free(p); }
    }

    [Fact]
    public async Task The_engine_starts_with_trading_off_answers_only_with_its_token_and_writes_no_password()
    {
        if (Library is null) return;

        // 127.0.0.1:9 is a closed port on this PC: the login attempt goes nowhere.
        var account = ConnectionConfig.ImportNative(AccountsTests.Bundle(50123456, "Example-Demo", "demo", "127.0.0.1:9"));
        var token = ConnectionConfig.NewToken();
        var config = ConnectionConfig.Host(account, Password, Path.Combine(_root, "accounts"), "desktop-test", token, requireFreshArm: true);

        var port = gd_desktop_start(config);
        Assert.True(port > 0, "the engine did not start: " + new SecretScrubber().Clean(LastError()));

        using var http = new HttpClient(new SocketsHttpHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(10) };
        // Without the token the local address answers nothing about the account.
        using (var refused = await http.GetAsync($"http://127.0.0.1:{port}/state"))
            Assert.Equal(HttpStatusCode.Unauthorized, refused.StatusCode);

        http.DefaultRequestHeaders.Authorization = new AuthenticationHeaderValue("Bearer", token);
        EngineSnapshot? state = null;
        for (var i = 0; i < 6; i++)
        {
            state = EngineSnapshot.Parse(await http.GetStringAsync($"http://127.0.0.1:{port}/state"));
            Assert.NotNull(state);
            // A connected account starts with trading off, and stays off: nothing here arms it.
            Assert.False(state!.Armed);
            // No broker was reached, so nothing may look connected.
            Assert.False(state.TransportUp);
            Assert.False(AccountView.ShowsBroker(state, account.MtLogin));
            await Task.Delay(500);
        }
        var status = AccountWords.Status(connected: true, brokerUp: state!.TransportUp, state.Balance, state.Currency, state.BrokerError, null, null, true, account.MtLogin, state.Login);
        Assert.NotEqual(Link.Connected, status.Link);
        Assert.DoesNotContain(Password, state.BrokerError ?? "");

        // The engine answers the state with nothing secret in it.
        var raw = await http.GetStringAsync($"http://127.0.0.1:{port}/state");
        Assert.DoesNotContain(Password, raw);

        gd_desktop_stop();

        // Nothing the engine or the app wrote for this account holds the password.
        var files = Directory.EnumerateFiles(_root, "*", SearchOption.AllDirectories).ToList();
        Assert.Contains(files, f => f.EndsWith("native-profile.json", StringComparison.Ordinal));
        Assert.Contains(files, f => f.EndsWith("ledger.db", StringComparison.Ordinal));
        foreach (var file in files)
        {
            byte[] bytes;
            await using (var stream = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
            {
                bytes = new byte[stream.Length];
                await stream.ReadExactlyAsync(bytes);
            }
            Assert.False(Holds(bytes, Encoding.UTF8.GetBytes(Password)) || Holds(bytes, Encoding.Unicode.GetBytes(Password)),
                $"{Path.GetFileName(file)} holds the password in plain text");
        }
    }

    private static bool Holds(byte[] hay, byte[] needle)
    {
        for (var i = 0; i + needle.Length <= hay.Length; i++)
        {
            var j = 0;
            while (j < needle.Length && hay[i + j] == needle[j]) j++;
            if (j == needle.Length) return true;
        }
        return false;
    }
}
