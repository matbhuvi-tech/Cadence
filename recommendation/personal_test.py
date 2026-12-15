"""Score personal searches after decoding. No prompt text goes to Whisper."""
import re

from engine import key

PROMPTS = {
    "ta-1": "மௌன ராகம்",
    "ta-2": "பூங்காற்று புதிதானது",
    "ta-3": "நின்னுக்கோரி வர்ணம்",
    "ta-4": "எடுடா அந்த சூரிய மேளம்",
    "en-1": "SPB and Janaki duet songs",
    "mixed-1": "இளையராஜா 1980s melody songs",
    "en-2": "Songs composed by MSV and sung by TMS",
}

# Match the entire search to avoid credit for partial names or dropped filters.
SPB = "(?:spb|spbalasubrahmanyam|spbalasubramaniam|எஸ்பிபி)"
JANAKI = "(?:s?ja+na+k[iy]|ஜானகி)"
PATTERNS = {
    "ta-1": "(?:மௌன|மெளன|மவு[ணன])ராகம்|mounara+gam|maunara+gam",
    "ta-2": "poonga+tr+upu[td]hi[td]ha+na[td]hu",
    "ta-3": "ninnuko+rivarnam",
    "ta-4": "edudaan[td]hasu+riyame+lam",
    "en-1": f"(?:{SPB}and{JANAKI}|{JANAKI}and{SPB})duets?(?:songs?)?",
    "mixed-1": "(?:இளையராஜா|ilai?yara+ja)(?:1980s|eighties|nineteeneighties|80s)melody(?:songs?)?",
    "en-2": "(?:songs)?composedby(?:msv|msviswanathan)andsungby(?:tms|tmsoundararajan)",
}


def score_personal(prompt_id, transcript):
    heard = key(transcript.strip(" .,?!"))
    exact = heard == key(PROMPTS[prompt_id])
    normalized = re.sub(r"[,!?‘’'-]", "", heard.replace("&", "and"))
    correct = exact or re.fullmatch(PATTERNS[prompt_id], normalized) is not None
    return dict(exact=exact, correct=correct)

