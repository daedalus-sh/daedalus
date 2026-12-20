#!/bin/sh
# Hermes' speech-to-text command (stt.provider = local_command, template in
# hermes-agent.nix): $1 is the audio, already converted to WAV by Hermes
# (Telegram voice notes are Opus-in-Ogg, which the gateway's whisper-server
# refuses); $2 is the directory Hermes reads the *.txt transcript from.
# The language is left to Whisper, which detects it. `stt` is the gateway
# alias for speech to text. LITELLM_API_KEY and STT_OPENAI_BASE_URL are the
# agent's own environment, the same virtual key as every other call.
set -eu
curl --silent --show-error --fail-with-body --max-time 280 \
  "${STT_OPENAI_BASE_URL}/audio/transcriptions" \
  --header "Authorization: Bearer ${LITELLM_API_KEY}" \
  --form model=stt \
  --form "file=@${1}" \
  --output "${2}/response.json"
exec python3 -c 'import json, sys; open(sys.argv[2], "w").write(json.load(open(sys.argv[1]))["text"].strip())' \
  "${2}/response.json" "${2}/transcript.txt"
