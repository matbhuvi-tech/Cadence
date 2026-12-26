FROM python:3.12-slim

RUN apt-get update && apt-get install -y --no-install-recommends openssl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 10001 --create-home cadence
WORKDIR /app
COPY requirements.txt ./
RUN pip install --no-cache-dir -r requirements.txt
COPY . ./
USER 10001:10001
ENV PYTHONUNBUFFERED=1 HF_HOME=/data/huggingface
ENTRYPOINT ["python", "server.py"]
CMD ["--data-dir", "/data", "--no-audio-worker"]
