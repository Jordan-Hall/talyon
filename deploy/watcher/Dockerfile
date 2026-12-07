# The Telegram watcher as a container: reads the signal channels and hands
# each message to the desk and the hub. faster-whisper transcribes voice
# notes (its model is cached in /watch/models across restarts). av is pinned:
# PyAV 19 dropped the metadata_errors keyword faster-whisper 1.2.1 passes.
FROM python:3.12-slim
RUN pip install --no-cache-dir telethon==1.44.0 faster-whisper==1.2.1 av==18.1.1 \
    && useradd --system --uid 10003 --home /watch watch \
    && mkdir -p /watch && chown watch /watch
ENV HF_HOME=/watch/models PYTHONUNBUFFERED=1
COPY telegram_signals.py /app/tools/telegram_signals.py
COPY entry.sh /app/entry.sh
WORKDIR /watch
USER watch
ENTRYPOINT ["sh", "/app/entry.sh"]
