FROM ghcr.io/astral-sh/uv:latest AS uv
FROM python:3.12-slim
COPY --from=uv /uv /uvx /bin/
WORKDIR /app/ingestion
COPY ingestion/pyproject.toml ingestion/uv.lock ./
RUN uv sync --locked --no-dev
COPY ingestion/ ./
CMD ["uv", "run", "--locked", "python", "ingest.py"]
