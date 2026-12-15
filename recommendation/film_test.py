"""English-led voice benchmark. Never dispatch a playback action."""
import re
from engine import key

# Each row specifies an independent expected action, filter and title variants.
CASES = [
    ("Play songs from", "play", "", "ரோஜா", "Roja", "Rojaa"),
    ("Find the soundtrack of", "find", "", "மௌன ராகம்", "Mouna Ragam", "Mouna Raagam", "Mouna Ragaam", "மெளன ராகம்"),
    ("Queue the songs from", "queue", "", "தளபதி", "Thalapathi", "Thalapathy", "Dalapathi"),
    ("Show me songs from", "find", "", "அலைபாயுதே", "Alaipayuthey", "Alaipayuthe", "Alai Paayuthey"),
    ("Play the duets from", "play", "duets", "புன்னகை மன்னன்", "Punnagai Mannan"),
    ("Find songs from", "find", "", "நாயகன்", "Nayagan", "Naayagan", "Nayakan"),
    ("Play the soundtrack from", "play", "", "விண்ணைத்தாண்டி வருவாயா", "Vinnaithaandi Varuvaayaa", "Vinnaithandi Varuvaya"),
    ("Queue songs from", "queue", "", "காதலன்", "Kadhalan", "Kaadhalan", "Kathalan"),
    ("Play songs from the movie", "play", "", "முதல் மரியாதை", "Muthal Mariyathai", "Mudhal Mariyadhai"),
    ("Can you play songs from", "play", "", "கண்டுகொண்டேன் கண்டுகொண்டேன்", "Kandukondain Kandukondain", "Kandukonden Kandukonden"),
]
PROMPTS = {f"mixed-{i}": f"{row[0]} {row[3]}" for i, row in enumerate(CASES, 1)}


def score_film(prompt_id, transcript):
    _, action, constraint, *names = CASES[int(prompt_id.split("-")[1]) - 1]
    words = re.sub(r"[,?!.]", " ", transcript.casefold())
    match = re.fullmatch(
        r"(?:can you |please )?(play|queue|find|show me) (?:the )?"
        r"(songs|soundtrack|duets) (?:from|of) (?:the (?:movie|film) )?(.+)",
        " ".join(words.split()))
    heard = match[1] if match else ""
    if heard == "show me":
        heard = "find"
    tokens = words.split()
    names = {key(name) for name in names}
    title_ok = any(key(" ".join(tokens[i:])) in names for i in range(max(0, len(tokens)-6), len(tokens)))
    command_ok = bool(match and heard == action and (match[2] == "duets") == (constraint == "duets"))
    return dict(exact=key(transcript.strip(" .,?!")) == key(PROMPTS[prompt_id]),
                correct=command_ok and key(match[3]) in names, title_ok=title_ok, command_ok=command_ok)
