"""The music and the clicks of the film, all made from sines and noise: python music.py out.wav"""
import sys, wave
import numpy as np

RATE, BEAT, LONG = 48000, 60 / 96, 30.0
rng = np.random.default_rng(9)
mix = np.zeros((2, int(LONG * RATE) + RATE * 4), np.float32)
wet = np.zeros_like(mix)


def put(sound, at, gain=1.0, pan=0.0, room=0.0):
    i = int(max(at, 0) * RATE)
    for side, g in enumerate((np.cos((pan + 1) * np.pi / 4), np.sin((pan + 1) * np.pi / 4))):
        n = min(len(sound), mix.shape[1] - i)
        mix[side, i:i + n] += sound[:n] * gain * g
        wet[side, i:i + n] += sound[:n] * gain * g * room


def time(seconds):
    return np.arange(int(seconds * RATE)) / RATE


def hertz(note):
    return 440 * 2 ** ((note - 69) / 12)


def pad(notes, length):
    t = time(length + 1.2)
    shape = np.minimum(t / 0.5, 1) * np.clip((length + 1.2 - t) / 1.2, 0, 1)
    s = sum(np.sin(2 * np.pi * hertz(n) * d * t + k) / (1 + 0.4 * h) for n in notes for h, k in ((0, 0.0), (1, 1.1)) for d in (0.9985 * (h + 1), 1.0015 * (h + 1)))
    return s * shape / len(notes) / 3


def pluck(note, length=1.1):
    t = time(length)
    f = hertz(note)
    return (np.sin(2 * np.pi * f * t + 1.6 * np.exp(-t * 9) * np.sin(2 * np.pi * f * 2 * t)) * np.exp(-t * 4.2)) * np.minimum(t / 0.004, 1)


def bass(note, length):
    t = time(length)
    return np.tanh(1.5 * np.sin(2 * np.pi * hertz(note) * t)) * np.minimum(t / 0.01, 1) * np.clip((length - t) / 0.08, 0, 1) * np.exp(-t * 0.9)


def kick():
    t = time(0.32)
    return np.sin(2 * np.pi * (46 * t + 5.2 * (1 - np.exp(-t * 32)))) * np.exp(-t * 11)


def air(length, low, high, decay):
    n = int(length * RATE)
    f = np.fft.rfft(rng.normal(0, 1, n))
    at = np.fft.rfftfreq(n, 1 / RATE)
    f *= np.exp(-np.log(np.maximum(at, 1) / np.sqrt(low * high)) ** 2 / (2 * np.log(high / low) ** 2 / 6))
    s = np.fft.irfft(f, n)
    return s / np.abs(s).max() * np.exp(-time(length)[:n] * decay)


def swell(length):
    s = air(length, 500, 5000, 0)
    t = np.linspace(0, 1, len(s))
    return s * np.sin(np.pi * t ** 1.6) ** 2


CHORDS = [(41, [57, 60, 64, 67]), (43, [59, 62, 66, 69]), (40, [55, 59, 62, 66]), (45, [57, 60, 64, 67])]
LINE = [76, 79, 81, 83, 81, 79, 76, 74]
bars = int(LONG / (4 * BEAT))
for bar in range(bars + 1):
    at = bar * 4 * BEAT
    low, notes = CHORDS[bar % 4]
    last = bar >= bars
    put(pad(notes, 4 * BEAT), at, 0.30, room=0.5)
    if bar >= 1 and not last:
        for beat in (0, 1.5, 2.5) if bar % 2 else (0, 2.5):
            put(bass(low, BEAT * 1.1), at + beat * BEAT, 0.20)
        for k in range(8):
            if (k * 5 + bar * 3) % 8 < 5:
                put(pluck(LINE[(k + bar * 2) % 8] - (12 if k % 3 else 0)), at + k * BEAT / 2, 0.085, pan=(-0.5, 0.45)[k % 2], room=0.9)
    if 2 <= bar and not last:
        for beat in range(4):
            put(kick(), at + beat * BEAT, 0.42 if beat % 2 == 0 else 0.30)
            put(air(0.06, 5000, 14000, 70), at + (beat + 0.5) * BEAT, 0.05, pan=0.25)
            if beat % 2:
                put(air(0.18, 900, 6000, 26), at + beat * BEAT, 0.085, pan=-0.1, room=0.4)


def click(at, gain=0.10):
    put(air(0.03, 1800, 7000, 190), at, gain, room=0.15)


# What happens on the screen, see `film.py`.
for at in (0.35, 2.5, 5.0, 8.13, 11.25, 16.25, 19.38, 21.88, 24.38, 27.5):
    put(swell(0.9), at - 0.45, 0.05, room=0.5)
for at in (5.74, 16.6, 17.45, 18.3, 21.95, 24.98):
    click(at, 0.16)
for k in range(7):
    click(9.13 + k * 0.13, 0.07)
for k in range(5):
    click(14.6 + k * 0.14, 0.07)

n = mix.shape[1]
t = time(2.2)
tail = np.stack([rng.normal(0, 1, len(t)) * np.exp(-t * 3.2) for _ in range(2)])
size = n + len(t)
room = np.fft.irfft(np.fft.rfft(wet, size) * np.fft.rfft(tail, size), size)[:, :n]
mix = mix + room / np.sqrt(len(t)) * 1.6
mix = mix[:, :int(LONG * RATE)]
fade = np.ones(mix.shape[1])
fade[-int(1.6 * RATE):] = np.linspace(1, 0, int(1.6 * RATE)) ** 1.5
mix = np.tanh(mix * fade / np.abs(mix).max() * 1.35) * 0.82
with wave.open(sys.argv[1], "wb") as w:
    w.setnchannels(2), w.setsampwidth(2), w.setframerate(RATE)
    w.writeframes((mix.T * 32767).astype("<i2").tobytes())
