# The Python BTC and gold desk (src.dual_desk) in watch mode: it reads prices
# and bars from the desk engine (BROKER_TRANSPORT=core, through
# src.core_state_shim), runs its strategies with APPLY=0, places nothing, posts
# nothing, and only checks in with the hub (src/harness/strategy_alerts.py).
FROM python:3.12-slim
RUN pip install --no-cache-dir python-dotenv \
    && useradd --system --uid 10004 --home /app desk
WORKDIR /app
COPY src /app/src
RUN mkdir -p /app/state /app/logs /app/data && chown -R desk /app
USER desk
ENV PYTHONUNBUFFERED=1
CMD ["python", "-m", "src.dual_desk"]
