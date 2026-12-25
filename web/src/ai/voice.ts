// Browser-native Press & Talk voice capture + local speech synthesis for Talyon's in-place AI.
// Uses the device's built-in Web Speech API (zero API keys, zero custom audio uploads).

interface SpeechRecognitionResultLike {
  readonly isFinal: boolean;
  readonly 0?: { readonly transcript: string };
}

interface SpeechRecognitionEventLike {
  readonly resultIndex: number;
  readonly results: ArrayLike<SpeechRecognitionResultLike>;
}

interface SpeechRecognitionErrorEventLike {
  readonly error: string;
}

interface SpeechRecognitionInstance {
  lang: string;
  continuous: boolean;
  interimResults: boolean;
  maxAlternatives: number;
  onresult: ((e: SpeechRecognitionEventLike) => void) | null;
  onerror: ((e: SpeechRecognitionErrorEventLike) => void) | null;
  onend: (() => void) | null;
  start(): void;
  stop(): void;
  abort(): void;
}

type SpeechRecognitionCtor = new () => SpeechRecognitionInstance;

function getSpeechCtor(): SpeechRecognitionCtor | null {
  if (typeof window === "undefined") return null;
  const w = window as unknown as {
    SpeechRecognition?: SpeechRecognitionCtor;
    webkitSpeechRecognition?: SpeechRecognitionCtor;
  };
  return w.SpeechRecognition ?? w.webkitSpeechRecognition ?? null;
}

export function voiceCaptureSupported(): boolean {
  return getSpeechCtor() !== null;
}

export function voiceReplySupported(): boolean {
  return typeof window !== "undefined" && "speechSynthesis" in window && typeof SpeechSynthesisUtterance !== "undefined";
}

export interface VoiceSession {
  stop(): void;
  cancel(): void;
}

export function startVoiceCapture(handlers: {
  onPartial: (transcript: string) => void;
  onFinal: (transcript: string) => void;
  onError: (message: string) => void;
  onEnd: () => void;
}): VoiceSession | null {
  const Ctor = getSpeechCtor();
  if (!Ctor) {
    handlers.onError("Voice input is not supported in this browser. Type your question instead.");
    return null;
  }
  const rec = new Ctor();
  rec.lang = typeof navigator !== "undefined" && navigator.language ? navigator.language : "en-GB";
  rec.continuous = false;
  rec.interimResults = true;
  rec.maxAlternatives = 1;

  let latestTranscript = "";
  let delivered = false;
  let cancelled = false;

  const deliverIfReady = () => {
    if (delivered || cancelled) return;
    const text = latestTranscript.trim();
    if (text) {
      delivered = true;
      handlers.onFinal(text);
    }
  };

  rec.onresult = (e) => {
    let combined = "";
    let hasFinal = false;
    for (let i = 0; i < e.results.length; i += 1) {
      const seg = e.results[i];
      if (!seg) continue;
      combined += seg[0]?.transcript ?? "";
      if (seg.isFinal) hasFinal = true;
    }
    latestTranscript = combined.trim();
    if (latestTranscript) handlers.onPartial(latestTranscript);
    if (hasFinal) deliverIfReady();
  };

  rec.onerror = (e) => {
    if (cancelled) return;
    if (e.error === "aborted") return;
    const msg =
      e.error === "not-allowed" || e.error === "service-not-allowed"
        ? "Microphone access was blocked. Allow the mic in browser settings to talk."
        : e.error === "no-speech"
          ? "Didn't catch any speech. Hold Talk and try again."
          : "Voice recognition couldn't hear that. Try again or type below.";
    handlers.onError(msg);
  };

  rec.onend = () => {
    deliverIfReady();
    handlers.onEnd();
  };

  try {
    rec.start();
  } catch {
    handlers.onError("Microphone is busy. Try again in a moment.");
    return null;
  }

  return {
    stop() {
      try {
        rec.stop();
      } catch {
        // Ignore stop errors if already ended.
      }
    },
    cancel() {
      cancelled = true;
      try {
        rec.abort();
      } catch {
        // Ignore abort errors.
      }
    },
  };
}

export function speakVoiceReply(text: string): void {
  if (!voiceReplySupported()) return;
  const clean = text.replace(/[▲▼●]/g, "").trim().slice(0, 260);
  if (!clean) return;
  try {
    window.speechSynthesis.cancel();
    const utt = new SpeechSynthesisUtterance(clean);
    utt.rate = 1.05;
    window.speechSynthesis.speak(utt);
  } catch {
    // Ignore browser TTS restriction errors.
  }
}

export function stopVoiceReply(): void {
  if (!voiceReplySupported()) return;
  try {
    window.speechSynthesis.cancel();
  } catch {
    // Ignore.
  }
}
