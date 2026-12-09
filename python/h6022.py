"""Client Python per il WebSocket binario `/ws` di h6022-server.

Ogni messaggio binario contiene un frame: intestazione little-endian di 40 byte
seguita dai campioni f32 di CH1 e, se presenti, di CH2.

Con `fmt="u8"` il server invia i codici ADC a 8 bit con la scala per canale
(magia `H6022WS2`): 4 volte meno banda, senza perdita. `decode_frame` li
riporta in volt, quindi il risultato è lo stesso.
"""

from __future__ import annotations

import json
import struct
import warnings
from dataclasses import dataclass
from typing import Iterator
from urllib.parse import urlsplit, urlunsplit, urlencode

import numpy as np

MAGIC = b"H6022WS1"
MAGIC_U8 = b"H6022WS2"
# magia, sequence, sample_rate_hz, t0_s, campioni per canale, canali, triggered, riservati
HEADER_FMT = "<8sQddIBB2x"
HEADER_LEN = struct.calcsize(HEADER_FMT)  # 40


@dataclass
class Frame:
    sequence: int
    sample_rate_hz: float
    t0_s: float
    triggered: bool
    ch1: np.ndarray
    ch2: np.ndarray | None


def decode_frame(data: bytes) -> Frame:
    """Decodifica un messaggio binario del server. Solleva ValueError se non valido."""
    if len(data) < HEADER_LEN:
        raise ValueError(f"frame troncato: {len(data)} byte, intestazione di {HEADER_LEN}")

    magic, seq, sample_rate, t0, n, channels, triggered = struct.unpack_from(HEADER_FMT, data)
    if magic not in (MAGIC, MAGIC_U8):
        raise ValueError(f"magia non valida: {magic!r}")
    if channels not in (1, 2):
        raise ValueError(f"numero di canali non valido: {channels}")
    if triggered not in (0, 1):
        raise ValueError(f"campo triggered non valido: {triggered}")

    if magic == MAGIC_U8:
        # Per canale zero e volts_per_code f32, poi i codici u8: volt = (codice - zero) * vpc.
        expected = HEADER_LEN + channels * 8 + n * channels
    else:
        expected = HEADER_LEN + n * channels * 4
    if len(data) != expected:
        raise ValueError(f"lunghezza errata: {len(data)} byte, attesi {expected}")

    if magic == MAGIC_U8:
        scales = np.frombuffer(data, dtype="<f4", count=2 * channels, offset=HEADER_LEN)
        codes = np.frombuffer(data, dtype=np.uint8, count=n * channels, offset=HEADER_LEN + 8 * channels)
        per_channel = [
            ((codes[i * n:(i + 1) * n].astype(np.float32) - scales[2 * i]) * scales[2 * i + 1])
            for i in range(channels)
        ]
    else:
        samples = np.frombuffer(data, dtype="<f4", count=n * channels, offset=HEADER_LEN).astype(np.float32)
        per_channel = [samples[i * n:(i + 1) * n] for i in range(channels)]
    ch1 = per_channel[0]
    ch2 = per_channel[1] if channels == 2 else None

    return Frame(
        sequence=seq,
        sample_rate_hz=sample_rate,
        t0_s=t0,
        triggered=bool(triggered),
        ch1=ch1,
        ch2=ch2,
    )


def time_axis(frame: Frame) -> np.ndarray:
    """Asse dei tempi in secondi, uno per campione di CH1."""
    n = frame.ch1.shape[0]
    return frame.t0_s + np.arange(n, dtype=np.float64) / frame.sample_rate_hz


def frames(
    url: str = "ws://127.0.0.1:6022/ws",
    max_fps: int = 30,
    count: int | None = None,
    fmt: str = "f32",
    token: str | None = None,
) -> Iterator[Frame]:
    """Riceve frame dal server. Si ferma dopo `count` frame, se indicato.

    `fmt="u8"` chiede i codici ADC: 4 volte meno banda, stessi volt dopo la decodifica.
    `token` serve con un server avviato con `h6022 serve --lan --token ...` (o H6022_TOKEN).
    """
    from websockets.sync.client import connect

    if not 1 <= max_fps <= 120:
        raise ValueError(f"max_fps fuori intervallo 1..120: {max_fps}")
    if fmt not in ("f32", "u8"):
        raise ValueError(f"fmt non valido: {fmt!r}, usa 'f32' o 'u8'")
    if count is not None and count <= 0:
        return

    parts = urlsplit(url)
    sep = "&" if parts.query else ""
    query = parts.query + sep + urlencode({"max_fps": max_fps, "format": fmt})
    full_url = urlunsplit(parts._replace(query=query))

    received = 0
    headers = {"Authorization": f"Bearer {token}"} if token else None
    with connect(full_url, additional_headers=headers) as ws:
        while count is None or received < count:
            message = ws.recv()
            if isinstance(message, str):
                # Stato del dispositivo: senza Hantek il server non manda frame e riprende da solo.
                if json.loads(message).get("device") == "missing":
                    warnings.warn("nessun Hantek collegato al server, aspetto", stacklevel=2)
                continue
            yield decode_frame(message)
            received += 1
