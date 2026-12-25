using System;
using System.Threading;
using System.Threading.Tasks;
using global::Windows.Media.Core;
using global::Windows.Media.Playback;
using global::Windows.Media.SpeechRecognition;
using global::Windows.Media.SpeechSynthesis;

namespace Kedge.Desktop.Windows.Services;

/// <summary>
/// Built-in Windows Press & Talk speech capture + local voice reply for the in-place Chart AI flyout.
/// Uses Windows' native SpeechRecognizer and SpeechSynthesizer with zero external API keys.
/// </summary>
internal static class LocalVoiceService
{
    private static MediaPlayer? _player;

    public static async Task<(string? Text, string? Error)> ListenOnceAsync(CancellationToken ct = default)
    {
        try
        {
            using var recognizer = new SpeechRecognizer();
            await recognizer.CompileConstraintsAsync().AsTask(ct);
            recognizer.Timeouts.InitialSilenceTimeout = TimeSpan.FromSeconds(5);
            recognizer.Timeouts.EndSilenceTimeout = TimeSpan.FromSeconds(1.2);
            var result = await recognizer.RecognizeAsync().AsTask(ct);
            var text = result?.Text?.Trim();
            if (string.IsNullOrWhiteSpace(text))
                return (null, "Didn't catch any speech. Tap Talk and try again, or type below.");
            return (text, null);
        }
        catch (OperationCanceledException)
        {
            return (null, null);
        }
        catch (Exception ex)
        {
            var hint = ex.HResult == unchecked((int)0x80045509)
                ? "Enable Windows Speech Recognition (Settings › Privacy › Speech) to talk, or type below."
                : "Microphone or Windows Speech is unavailable just now. Type your question below.";
            return (null, hint);
        }
    }

    public static async Task SpeakAsync(string text)
    {
        var clean = (text ?? "").Replace("▲", "").Replace("▼", "").Replace("●", "").Trim();
        if (clean.Length == 0) return;
        if (clean.Length > 260) clean = clean[..260];
        StopSpeaking();
        try
        {
            using var synth = new SpeechSynthesizer();
            synth.Options.SpeakingRate = 1.05;
            var stream = await synth.SynthesizeTextToStreamAsync(clean);
            var player = new MediaPlayer();
            _player = player;
            player.MediaEnded += (_, _) =>
            {
                if (ReferenceEquals(_player, player)) StopSpeaking();
            };
            player.Source = MediaSource.CreateFromStream(stream, stream.ContentType);
            player.Play();
        }
        catch
        {
            // Ignore audio device errors gracefully.
        }
    }

    public static void StopSpeaking()
    {
        var old = Interlocked.Exchange(ref _player, null);
        old?.Dispose();
    }
}
