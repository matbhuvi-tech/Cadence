// Parent relationships from the supplied genre tree.
const parents: Record<string, string[]> = {
  "african": [],
  "african heavy metal": [
    "african"
  ],
  "african hip hop": [
    "african"
  ],
  "afrobeat": [
    "african"
  ],
  "apala": [
    "african"
  ],
  "benga": [
    "african"
  ],
  "bikutsi": [
    "african"
  ],
  "bongo flava": [
    "african"
  ],
  "cape jazz": [
    "african"
  ],
  "chimurenga": [
    "african"
  ],
  "coupé-décalé": [
    "african"
  ],
  "egyptian": [
    "african"
  ],
  "fuji music": [
    "african"
  ],
  "genge": [
    "african"
  ],
  "highlife": [
    "african"
  ],
  "hiplife": [
    "african"
  ],
  "isicathamiya": [
    "african"
  ],
  "jit": [
    "african"
  ],
  "jùjú": [
    "african"
  ],
  "kapuka": [
    "african"
  ],
  "kizomba": [
    "african"
  ],
  "kuduro": [
    "african"
  ],
  "kwaito": [
    "african"
  ],
  "kwela": [
    "african"
  ],
  "makossa": [
    "african"
  ],
  "maloya": [
    "african"
  ],
  "marrabenta": [
    "african"
  ],
  "mbalax": [
    "african"
  ],
  "mbaqanga": [
    "african"
  ],
  "mbube": [
    "african"
  ],
  "morna": [
    "african"
  ],
  "museve": [
    "african"
  ],
  "palm-wine": [
    "african"
  ],
  "raï": [
    "african"
  ],
  "sakara": [
    "african"
  ],
  "sega": [
    "african"
  ],
  "seggae": [
    "african"
  ],
  "semba": [
    "african"
  ],
  "shangaan electro": [
    "african"
  ],
  "soukous": [
    "african"
  ],
  "taarab": [
    "african"
  ],
  "zouglou": [
    "african"
  ],
  "asian": [],
  "east asian": [
    "asian"
  ],
  "anison": [
    "east asian"
  ],
  "c-pop": [
    "east asian"
  ],
  "cantopop": [
    "east asian"
  ],
  "enka": [
    "east asian"
  ],
  "hong kong english pop": [
    "east asian"
  ],
  "j-pop": [
    "east asian"
  ],
  "k-pop": [
    "east asian"
  ],
  "kayōkyoku": [
    "east asian"
  ],
  "korean pop": [
    "east asian"
  ],
  "mandopop": [
    "east asian"
  ],
  "onkyokei": [
    "east asian"
  ],
  "taiwanese pop": [
    "east asian"
  ],
  "fann at-tanbura": [
    "asian"
  ],
  "fijiri": [
    "asian"
  ],
  "khaliji": [
    "asian"
  ],
  "liwa": [
    "asian"
  ],
  "sawt": [
    "asian"
  ],
  "south and southeast asian": [
    "asian"
  ],
  "baila": [
    "south and southeast asian"
  ],
  "bhangra": [
    "south and southeast asian"
  ],
  "bhojpuri": [
    "south and southeast asian"
  ],
  "dangdut": [
    "south and southeast asian"
  ],
  "filmi": [
    "south and southeast asian"
  ],
  "indian pop": [
    "south and southeast asian"
  ],
  "lavani": [
    "south and southeast asian"
  ],
  "luk thung": [
    "south and southeast asian"
  ],
  "luk krung": [
    "luk thung"
  ],
  "manila sound": [
    "south and southeast asian"
  ],
  "morlam": [
    "south and southeast asian"
  ],
  "pinoy pop": [
    "south and southeast asian"
  ],
  "pop sunda": [
    "south and southeast asian"
  ],
  "ragini": [
    "south and southeast asian"
  ],
  "thai pop": [
    "south and southeast asian"
  ],
  "avant-garde": [],
  "experimental music": [
    "avant-garde"
  ],
  "lo-fi": [
    "avant-garde"
  ],
  "musique concrète": [
    "avant-garde"
  ],
  "blues": [],
  "african blues": [
    "blues"
  ],
  "blues rock": [
    "blues"
  ],
  "blues shouter": [
    "blues"
  ],
  "british blues": [
    "blues"
  ],
  "canadian blues": [
    "blues"
  ],
  "chicago blues": [
    "blues"
  ],
  "classic female blues": [
    "blues"
  ],
  "contemporary r&b": [
    "blues"
  ],
  "country blues": [
    "blues"
  ],
  "delta blues": [
    "blues"
  ],
  "detroit blues": [
    "blues"
  ],
  "electric blues": [
    "blues"
  ],
  "gospel blues": [
    "blues"
  ],
  "hill country blues": [
    "blues"
  ],
  "hokum blues": [
    "blues"
  ],
  "jazz blues": [
    "blues"
  ],
  "jump blues": [
    "blues"
  ],
  "kansas city blues": [
    "blues"
  ],
  "louisiana blues": [
    "blues"
  ],
  "memphis blues": [
    "blues"
  ],
  "piano blues": [
    "blues"
  ],
  "piedmont blues": [
    "blues"
  ],
  "punk blues": [
    "blues"
  ],
  "soul blues": [
    "blues"
  ],
  "st. louis blues": [
    "blues"
  ],
  "swamp blues": [
    "blues"
  ],
  "texas blues": [
    "blues"
  ],
  "west coast blues": [
    "blues"
  ],
  "caribbean and latin american": [],
  "bachata": [
    "caribbean and latin american"
  ],
  "baithak gana": [
    "caribbean and latin american"
  ],
  "bolero": [
    "caribbean and latin american"
  ],
  "brazilian": [
    "caribbean and latin american"
  ],
  "axé": [
    "brazilian"
  ],
  "bossa nova": [
    "brazilian"
  ],
  "brazilian rock": [
    "brazilian"
  ],
  "brega": [
    "brazilian"
  ],
  "choro": [
    "brazilian"
  ],
  "forró": [
    "brazilian"
  ],
  "frevo": [
    "brazilian"
  ],
  "funk carioca": [
    "brazilian"
  ],
  "lambada": [
    "brazilian"
  ],
  "maracatu": [
    "brazilian"
  ],
  "música popular brasileira": [
    "brazilian"
  ],
  "música sertaneja": [
    "brazilian"
  ],
  "pagode": [
    "brazilian"
  ],
  "samba": [
    "brazilian"
  ],
  "samba rock": [
    "brazilian"
  ],
  "tecnobrega": [
    "brazilian"
  ],
  "tropicalia": [
    "brazilian"
  ],
  "zouk-lambada": [
    "brazilian"
  ],
  "calypso": [
    "caribbean and latin american"
  ],
  "chutney": [
    "caribbean and latin american"
  ],
  "chutney soca": [
    "caribbean and latin american"
  ],
  "compas": [
    "caribbean and latin american"
  ],
  "folklore argentino": [
    "caribbean and latin american"
  ],
  "mambo": [
    "caribbean and latin american"
  ],
  "merengue": [
    "caribbean and latin american"
  ],
  "méringue": [
    "caribbean and latin american"
  ],
  "other latin": [
    "caribbean and latin american"
  ],
  "chicha": [
    "other latin"
  ],
  "criolla": [
    "other latin"
  ],
  "cumbia": [
    "other latin"
  ],
  "huayno": [
    "other latin"
  ],
  "mariachi": [
    "other latin"
  ],
  "ranchera": [
    "other latin"
  ],
  "tejano": [
    "other latin"
  ],
  "punta": [
    "caribbean and latin american"
  ],
  "punta rock": [
    "caribbean and latin american"
  ],
  "rasin": [
    "caribbean and latin american"
  ],
  "reggaeton": [
    "caribbean and latin american"
  ],
  "salsa": [
    "caribbean and latin american"
  ],
  "soca": [
    "caribbean and latin american"
  ],
  "son": [
    "caribbean and latin american"
  ],
  "timba": [
    "caribbean and latin american"
  ],
  "twoubadou": [
    "caribbean and latin american"
  ],
  "zouk": [
    "caribbean and latin american"
  ],
  "classical": [],
  "ballet": [
    "classical"
  ],
  "baroque": [
    "classical"
  ],
  "baroque music": [
    "baroque"
  ],
  "cantata": [
    "classical"
  ],
  "chamber music": [
    "classical"
  ],
  "string quartet": [
    "chamber music"
  ],
  "classical music": [
    "classical"
  ],
  "concerto": [
    "classical"
  ],
  "concerto grosso": [
    "concerto"
  ],
  "contemporary classical": [
    "classical"
  ],
  "modern classical": [
    "classical"
  ],
  "opera": [
    "classical"
  ],
  "oratorio": [
    "classical"
  ],
  "orchestra": [
    "classical"
  ],
  "orchestral": [
    "orchestra"
  ],
  "symphonic": [
    "orchestra"
  ],
  "symphony": [
    "orchestra"
  ],
  "organum": [
    "classical"
  ],
  "mass": [
    "classical"
  ],
  "requiem": [
    "mass"
  ],
  "sacred music": [
    "classical"
  ],
  "cantique": [
    "sacred music"
  ],
  "gregorian chant": [
    "sacred music"
  ],
  "sonata": [
    "classical"
  ],
  "comedy": [],
  "comedy music": [
    "comedy"
  ],
  "comedy rock": [
    "comedy"
  ],
  "humor": [
    "comedy"
  ],
  "parody music": [
    "comedy"
  ],
  "stand-up": [
    "comedy"
  ],
  "kabarett": [
    "comedy"
  ],
  "country": [],
  "alternative country": [
    "country"
  ],
  "cowpunk": [
    "alternative country"
  ],
  "americana": [
    "country"
  ],
  "australian country music": [
    "country"
  ],
  "bakersfield sound": [
    "country"
  ],
  "bluegrass": [
    "country"
  ],
  "progressive bluegrass": [
    "bluegrass"
  ],
  "reactionary bluegrass": [
    "bluegrass"
  ],
  "blues country": [
    "country"
  ],
  "cajun": [
    "country"
  ],
  "cajun fiddle tunes": [
    "cajun"
  ],
  "christian country music": [
    "country"
  ],
  "classic country": [
    "country"
  ],
  "close harmony": [
    "country"
  ],
  "country pop": [
    "country"
  ],
  "country rap": [
    "country"
  ],
  "country rock": [
    "country"
  ],
  "country soul": [
    "country"
  ],
  "cowboy/western music": [
    "country"
  ],
  "dansband music": [
    "country"
  ],
  "franco-country": [
    "country"
  ],
  "gulf and western": [
    "country"
  ],
  "hellbilly music": [
    "country"
  ],
  "hokum": [
    "country"
  ],
  "honky tonk": [
    "country"
  ],
  "instrumental country": [
    "country"
  ],
  "lubbock sound": [
    "country"
  ],
  "nashville sound": [
    "country"
  ],
  "neotraditional country": [
    "country"
  ],
  "outlaw country": [
    "country"
  ],
  "progressive country": [
    "country"
  ],
  "psychobilly/punkabilly": [
    "country"
  ],
  "red dirt": [
    "country"
  ],
  "rockabilly": [
    "country"
  ],
  "sertanejo": [
    "country"
  ],
  "texas country": [
    "country"
  ],
  "traditional country music": [
    "country"
  ],
  "truck-driving country": [
    "country"
  ],
  "western swing": [
    "country"
  ],
  "zydeco": [
    "country"
  ],
  "easy listening": [],
  "background music": [
    "easy listening"
  ],
  "beautiful music": [
    "easy listening"
  ],
  "elevator music": [
    "easy listening"
  ],
  "furniture music": [
    "easy listening"
  ],
  "lounge music": [
    "easy listening"
  ],
  "middle of the road": [
    "easy listening"
  ],
  "new-age music": [
    "easy listening"
  ],
  "electronic": [],
  "ambient": [
    "electronic"
  ],
  "ambient dub": [
    "ambient"
  ],
  "ambient house": [
    "ambient"
  ],
  "ambient techno": [
    "ambient"
  ],
  "dark ambient": [
    "ambient"
  ],
  "drone music": [
    "ambient"
  ],
  "illbient": [
    "ambient"
  ],
  "isolationism": [
    "ambient"
  ],
  "lowercase": [
    "ambient"
  ],
  "asian underground": [
    "electronic"
  ],
  "breakbeat": [
    "electronic"
  ],
  "4-beat": [
    "breakbeat"
  ],
  "acid breaks": [
    "breakbeat"
  ],
  "baltimore club": [
    "breakbeat"
  ],
  "big beat": [
    "breakbeat"
  ],
  "broken beat": [
    "breakbeat"
  ],
  "florida breaks": [
    "breakbeat"
  ],
  "nu skool breaks": [
    "breakbeat"
  ],
  "breaks": [
    "breakbeat"
  ],
  "chiptune": [
    "electronic"
  ],
  "bitpop": [
    "chiptune"
  ],
  "game boy music": [
    "chiptune"
  ],
  "nintendocore": [
    "chiptune"
  ],
  "video game music": [
    "chiptune"
  ],
  "yorkshire bleeps and bass": [
    "chiptune"
  ],
  "disco": [
    "electronic"
  ],
  "cosmic disco": [
    "disco"
  ],
  "disco polo": [
    "disco"
  ],
  "euro disco": [
    "disco"
  ],
  "italo disco": [
    "disco"
  ],
  "nu disco": [
    "disco"
  ],
  "space disco": [
    "disco"
  ],
  "downtempo": [
    "electronic"
  ],
  "acid jazz": [
    "downtempo"
  ],
  "balearic beat": [
    "downtempo"
  ],
  "chillout": [
    "downtempo"
  ],
  "dub music": [
    "downtempo"
  ],
  "dubtronica": [
    "downtempo"
  ],
  "ethnic electronica": [
    "downtempo"
  ],
  "moombahton": [
    "downtempo"
  ],
  "nu jazz": [
    "downtempo"
  ],
  "trip hop": [
    "downtempo"
  ],
  "drum and bass": [
    "electronic"
  ],
  "darkcore": [
    "drum and bass"
  ],
  "darkstep": [
    "drum and bass"
  ],
  "drumfunk": [
    "drum and bass"
  ],
  "drumstep": [
    "drum and bass"
  ],
  "hardstep": [
    "drum and bass"
  ],
  "intelligent drum and bass": [
    "drum and bass"
  ],
  "jump-up": [
    "drum and bass"
  ],
  "liquid funk": [
    "drum and bass"
  ],
  "neurofunk": [
    "drum and bass"
  ],
  "jungle": [
    "drum and bass"
  ],
  "darkside jungle": [
    "jungle"
  ],
  "ragga jungle": [
    "jungle"
  ],
  "old school jungle": [
    "jungle"
  ],
  "raggacore": [
    "drum and bass"
  ],
  "sambass": [
    "drum and bass"
  ],
  "techstep": [
    "drum and bass"
  ],
  "leftfield": [
    "drum and bass"
  ],
  "halftime": [
    "drum and bass"
  ],
  "electro": [
    "electronic"
  ],
  "crunk": [
    "electro"
  ],
  "electro backbeat": [
    "electro"
  ],
  "electro-grime": [
    "electro"
  ],
  "electropop": [
    "electro"
  ],
  "electroacoustic": [
    "electronic"
  ],
  "acousmatic music": [
    "electroacoustic"
  ],
  "computer music": [
    "electroacoustic"
  ],
  "electroacoustic improvisation": [
    "electroacoustic"
  ],
  "field recording": [
    "electroacoustic"
  ],
  "live coding": [
    "electroacoustic"
  ],
  "live electronics": [
    "electroacoustic"
  ],
  "soundscape composition": [
    "electroacoustic"
  ],
  "tape music": [
    "electroacoustic"
  ],
  "electronic rock": [
    "electronic"
  ],
  "alternative dance": [
    "electronic rock"
  ],
  "baggy": [
    "alternative dance"
  ],
  "madchester": [
    "alternative dance"
  ],
  "dance-punk": [
    "electronic rock"
  ],
  "dance-rock": [
    "electronic rock"
  ],
  "dark wave": [
    "electronic rock"
  ],
  "electroclash": [
    "electronic rock"
  ],
  "electronicore": [
    "electronic rock"
  ],
  "electropunk": [
    "electronic rock"
  ],
  "ethereal wave": [
    "electronic rock"
  ],
  "indietronica": [
    "electronic rock"
  ],
  "new rave": [
    "electronic rock"
  ],
  "space rock": [
    "electronic rock"
  ],
  "synth-pop": [
    "electronic rock"
  ],
  "synthpunk": [
    "electronic rock"
  ],
  "electronica": [
    "electronic"
  ],
  "berlin school": [
    "electronica"
  ],
  "chillwave": [
    "electronica"
  ],
  "electronic art music": [
    "electronica"
  ],
  "electronic dance music": [
    "electronica"
  ],
  "folktronica": [
    "electronica"
  ],
  "freestyle music": [
    "electronica"
  ],
  "glitch": [
    "electronica"
  ],
  "idm": [
    "electronica"
  ],
  "laptronica": [
    "electronica"
  ],
  "skweee": [
    "electronica"
  ],
  "sound art": [
    "electronica"
  ],
  "synthcore": [
    "electronica",
    "metalcore"
  ],
  "eurodance": [
    "electronic"
  ],
  "bubblegum dance": [
    "eurodance"
  ],
  "italo dance": [
    "eurodance"
  ],
  "turbofolk": [
    "eurodance"
  ],
  "hardcore": [
    "electronic"
  ],
  "bouncy house": [
    "hardcore"
  ],
  "bouncy techno": [
    "hardcore"
  ],
  "breakbeat hardcore": [
    "hardcore"
  ],
  "breakcore": [
    "hardcore"
  ],
  "digital hardcore": [
    "hardcore"
  ],
  "doomcore": [
    "hardcore"
  ],
  "dubstyle": [
    "hardcore"
  ],
  "gabber": [
    "hardcore"
  ],
  "happy hardcore": [
    "hardcore"
  ],
  "hardstyle": [
    "hardcore"
  ],
  "jumpstyle": [
    "hardcore"
  ],
  "old school hardcore": [
    "hardcore"
  ],
  "makina": [
    "hardcore"
  ],
  "speedcore": [
    "hardcore"
  ],
  "terrorcore": [
    "hardcore"
  ],
  "uk hardcore": [
    "hardcore"
  ],
  "hi-nrg": [
    "electronic"
  ],
  "eurobeat": [
    "hi-nrg"
  ],
  "hard nrg": [
    "hi-nrg"
  ],
  "new beat": [
    "hi-nrg"
  ],
  "house": [
    "electronic"
  ],
  "acid house": [
    "house"
  ],
  "chicago house": [
    "house"
  ],
  "deep house": [
    "house"
  ],
  "diva house": [
    "house"
  ],
  "dutch house": [
    "house"
  ],
  "electro house": [
    "house"
  ],
  "freestyle house": [
    "house"
  ],
  "french house": [
    "house"
  ],
  "funky house": [
    "house"
  ],
  "ghetto house": [
    "house"
  ],
  "hardbag": [
    "house"
  ],
  "hip house": [
    "house"
  ],
  "italo house": [
    "house"
  ],
  "latin house": [
    "house"
  ],
  "minimal house": [
    "house"
  ],
  "progressive house": [
    "house"
  ],
  "rave music": [
    "house"
  ],
  "swing house": [
    "house"
  ],
  "tech house": [
    "house"
  ],
  "tribal house": [
    "house"
  ],
  "uk hard house": [
    "house"
  ],
  "us garage": [
    "house"
  ],
  "vocal house": [
    "house"
  ],
  "industrial": [
    "electronic"
  ],
  "aggrotech": [
    "industrial"
  ],
  "coldwave": [
    "industrial"
  ],
  "cybergrind": [
    "industrial"
  ],
  "dark electro": [
    "industrial"
  ],
  "death industrial": [
    "industrial"
  ],
  "electro-industrial": [
    "industrial"
  ],
  "electronic body music": [
    "industrial"
  ],
  "futurepop": [
    "electronic body music"
  ],
  "industrial metal": [
    "industrial",
    "heavy metal"
  ],
  "neue deutsche härte": [
    "industrial metal"
  ],
  "industrial rock": [
    "industrial"
  ],
  "noise": [
    "industrial"
  ],
  "japanoise": [
    "noise"
  ],
  "power electronics": [
    "noise"
  ],
  "power noise": [
    "noise"
  ],
  "witch house": [
    "industrial"
  ],
  "juke": [
    "electronic"
  ],
  "footwork": [
    "juke"
  ],
  "post-disco": [
    "electronic"
  ],
  "boogie": [
    "post-disco"
  ],
  "dance-pop": [
    "post-disco"
  ],
  "progressive": [
    "electronic"
  ],
  "progressive house/trance": [
    "progressive"
  ],
  "disco house": [
    "progressive house/trance"
  ],
  "dream house": [
    "progressive house/trance"
  ],
  "space house": [
    "progressive house/trance"
  ],
  "progressive breaks": [
    "progressive"
  ],
  "progressive drum & bass": [
    "progressive"
  ],
  "progressive techno": [
    "progressive"
  ],
  "techno": [
    "electronic"
  ],
  "acid techno": [
    "techno"
  ],
  "detroit techno": [
    "techno"
  ],
  "dub techno": [
    "techno"
  ],
  "free tekno": [
    "techno"
  ],
  "ghettotech": [
    "techno"
  ],
  "industrial techno": [
    "techno"
  ],
  "minimal": [
    "techno"
  ],
  "nortec": [
    "techno"
  ],
  "schranz": [
    "techno"
  ],
  "techno-dnb": [
    "techno"
  ],
  "technopop": [
    "techno"
  ],
  "tecno brega": [
    "techno"
  ],
  "toytown techno": [
    "techno"
  ],
  "trance": [
    "electronic"
  ],
  "acid trance": [
    "trance"
  ],
  "classic trance": [
    "trance"
  ],
  "dream trance": [
    "trance"
  ],
  "psytrance": [
    "trance"
  ],
  "dark psytrance": [
    "psytrance"
  ],
  "full on": [
    "psytrance"
  ],
  "goa trance": [
    "psytrance"
  ],
  "psybreaks": [
    "psytrance"
  ],
  "psyprog": [
    "psytrance"
  ],
  "suomisaundi": [
    "psytrance"
  ],
  "hard trance": [
    "trance"
  ],
  "tech trance": [
    "trance"
  ],
  "uplifting trance": [
    "trance"
  ],
  "orchestral uplifting": [
    "uplifting trance"
  ],
  "vocal trance": [
    "trance"
  ],
  "uk garage": [
    "electronic"
  ],
  "2-step": [
    "uk garage"
  ],
  "4x4": [
    "uk garage"
  ],
  "bassline": [
    "uk garage"
  ],
  "breakstep": [
    "uk garage"
  ],
  "dubstep": [
    "uk garage"
  ],
  "funky": [
    "uk garage"
  ],
  "grime": [
    "uk garage"
  ],
  "speed garage": [
    "uk garage"
  ],
  "trap": [
    "uk garage"
  ],
  "folk": [],
  "american folk revival": [
    "folk"
  ],
  "anti-folk": [
    "folk"
  ],
  "british folk revival": [
    "folk"
  ],
  "celtic music": [
    "folk"
  ],
  "contemporary folk": [
    "folk"
  ],
  "filk music": [
    "folk"
  ],
  "freak folk": [
    "folk"
  ],
  "indie folk": [
    "folk"
  ],
  "industrial folk": [
    "folk"
  ],
  "neofolk": [
    "folk"
  ],
  "progressive folk": [
    "folk"
  ],
  "psychedelic folk": [
    "folk"
  ],
  "sung poetry": [
    "folk"
  ],
  "techno-folk": [
    "folk"
  ],
  "hip hop": [],
  "alternative hip hop": [
    "hip hop"
  ],
  "avant-garde hip hop": [
    "hip hop"
  ],
  "chap hop": [
    "hip hop"
  ],
  "christian hip hop": [
    "hip hop"
  ],
  "conscious hip hop": [
    "hip hop"
  ],
  "crunkcore": [
    "hip hop"
  ],
  "cumbia rap": [
    "hip hop"
  ],
  "east coast hip hop": [
    "hip hop"
  ],
  "brick city club": [
    "east coast hip hop"
  ],
  "hardcore hip hop": [
    "east coast hip hop",
    "hip hop"
  ],
  "mafioso rap": [
    "east coast hip hop"
  ],
  "new jersey hip hop": [
    "east coast hip hop"
  ],
  "electro music": [
    "hip hop"
  ],
  "freestyle rap": [
    "hip hop"
  ],
  "g-funk": [
    "hip hop"
  ],
  "gangsta rap": [
    "hip hop"
  ],
  "glitch hop": [
    "hip hop"
  ],
  "golden age hip hop": [
    "hip hop"
  ],
  "hip hop soul": [
    "hip hop"
  ],
  "hyphy": [
    "hip hop"
  ],
  "industrial hip hop": [
    "hip hop"
  ],
  "instrumental hip hop": [
    "hip hop"
  ],
  "jazz rap": [
    "hip hop"
  ],
  "low bap": [
    "hip hop"
  ],
  "lyrical hip hop": [
    "hip hop"
  ],
  "merenrap": [
    "hip hop"
  ],
  "midwest hip hop": [
    "hip hop"
  ],
  "chicago hip hop": [
    "midwest hip hop"
  ],
  "detroit hip hop": [
    "midwest hip hop"
  ],
  "horrorcore": [
    "midwest hip hop"
  ],
  "st. louis hip hop": [
    "midwest hip hop"
  ],
  "twin cities hip hop": [
    "midwest hip hop"
  ],
  "motswako": [
    "hip hop"
  ],
  "nerdcore": [
    "hip hop"
  ],
  "new jack swing": [
    "hip hop"
  ],
  "new school hip hop": [
    "hip hop"
  ],
  "old school hip hop": [
    "hip hop"
  ],
  "political hip hop": [
    "hip hop"
  ],
  "rap opera": [
    "hip hop"
  ],
  "rap rock": [
    "hip hop"
  ],
  "rap metal": [
    "rap rock"
  ],
  "rapcore": [
    "rap rock"
  ],
  "songo-salsa": [
    "hip hop"
  ],
  "southern hip hop": [
    "hip hop"
  ],
  "atlanta hip hop": [
    "southern hip hop"
  ],
  "snap music": [
    "atlanta hip hop"
  ],
  "bounce music": [
    "southern hip hop"
  ],
  "houston hip hop": [
    "southern hip hop"
  ],
  "chopped and screwed": [
    "houston hip hop"
  ],
  "miami bass": [
    "southern hip hop"
  ],
  "turntablism": [
    "hip hop"
  ],
  "underground hip hop": [
    "hip hop"
  ],
  "urban pasifika": [
    "hip hop"
  ],
  "west coast hip hop": [
    "hip hop"
  ],
  "chicano rap": [
    "west coast hip hop"
  ],
  "jerkin'": [
    "west coast hip hop"
  ],
  "austrian hip hop": [
    "hip hop"
  ],
  "german hip hop": [
    "hip hop"
  ],
  "jazz": [],
  "asian american jazz": [
    "jazz"
  ],
  "avant-garde jazz": [
    "jazz"
  ],
  "bebop": [
    "jazz"
  ],
  "boogie-woogie": [
    "jazz"
  ],
  "brass band": [
    "jazz"
  ],
  "british dance band": [
    "jazz"
  ],
  "chamber jazz": [
    "jazz"
  ],
  "continental jazz": [
    "jazz"
  ],
  "cool jazz": [
    "jazz"
  ],
  "crossover jazz": [
    "jazz"
  ],
  "cubop": [
    "jazz"
  ],
  "dixieland": [
    "jazz"
  ],
  "ethno jazz": [
    "jazz"
  ],
  "european free jazz": [
    "jazz"
  ],
  "free funk": [
    "jazz"
  ],
  "free improvisation": [
    "jazz"
  ],
  "free jazz": [
    "jazz"
  ],
  "gypsy jazz": [
    "jazz"
  ],
  "hard bop": [
    "jazz"
  ],
  "jazz fusion": [
    "jazz"
  ],
  "jazz rock": [
    "jazz"
  ],
  "jazz-funk": [
    "jazz"
  ],
  "kansas city jazz": [
    "jazz"
  ],
  "latin jazz": [
    "jazz"
  ],
  "livetronica": [
    "jazz"
  ],
  "m-base": [
    "jazz"
  ],
  "mainstream jazz": [
    "jazz"
  ],
  "modal jazz": [
    "jazz"
  ],
  "neo-bop jazz": [
    "jazz"
  ],
  "neo-swing": [
    "jazz"
  ],
  "novelty ragtime": [
    "jazz"
  ],
  "orchestral jazz": [
    "jazz"
  ],
  "post-bop": [
    "jazz"
  ],
  "punk jazz": [
    "jazz"
  ],
  "ragtime": [
    "jazz"
  ],
  "shibuya-kei": [
    "jazz"
  ],
  "ska jazz": [
    "jazz"
  ],
  "smooth jazz": [
    "jazz"
  ],
  "soul jazz": [
    "jazz"
  ],
  "straight-ahead jazz": [
    "jazz"
  ],
  "stride jazz": [
    "jazz"
  ],
  "swing": [
    "jazz"
  ],
  "third stream": [
    "jazz"
  ],
  "trad jazz": [
    "jazz"
  ],
  "vocal jazz": [
    "jazz"
  ],
  "west coast gypsy jazz": [
    "jazz"
  ],
  "west coast jazz": [
    "jazz"
  ],
  "kids music": [],
  "kinderlieder": [
    "kids music"
  ],
  "pop": [],
  "adult contemporary": [
    "pop"
  ],
  "arab pop": [
    "pop"
  ],
  "baroque pop": [
    "pop"
  ],
  "bubblegum pop": [
    "pop"
  ],
  "christian pop": [
    "pop"
  ],
  "classical crossover": [
    "pop"
  ],
  "europop": [
    "pop"
  ],
  "austropop": [
    "europop"
  ],
  "balkan pop": [
    "europop"
  ],
  "french pop": [
    "europop"
  ],
  "latin pop": [
    "europop"
  ],
  "laïkó": [
    "europop"
  ],
  "nederpop": [
    "europop"
  ],
  "russian pop": [
    "europop"
  ],
  "iranian pop": [
    "pop"
  ],
  "jangle pop": [
    "pop"
  ],
  "latin ballad": [
    "pop"
  ],
  "levenslied": [
    "pop"
  ],
  "louisiana swamp pop": [
    "pop"
  ],
  "mexican pop": [
    "pop"
  ],
  "motorpop": [
    "pop"
  ],
  "new romanticism": [
    "pop"
  ],
  "pop rap": [
    "pop"
  ],
  "popera": [
    "pop"
  ],
  "psychedelic pop": [
    "pop"
  ],
  "schlager": [
    "pop"
  ],
  "soft rock": [
    "pop"
  ],
  "sophisti-pop": [
    "pop"
  ],
  "space age pop": [
    "pop"
  ],
  "sunshine pop": [
    "pop"
  ],
  "surf pop": [
    "pop"
  ],
  "teen pop": [
    "pop"
  ],
  "traditional pop music": [
    "pop"
  ],
  "turkish pop": [
    "pop"
  ],
  "vispop": [
    "pop"
  ],
  "wonky pop": [
    "pop"
  ],
  "r&b": [],
  "funk": [
    "r&b"
  ],
  "deep funk": [
    "funk"
  ],
  "go-go": [
    "funk"
  ],
  "p-funk": [
    "funk"
  ],
  "synth funk": [
    "funk"
  ],
  "minneapolis sound": [
    "synth funk"
  ],
  "soul": [
    "r&b"
  ],
  "blue-eyed soul": [
    "soul"
  ],
  "neo soul": [
    "soul"
  ],
  "northern soul": [
    "soul"
  ],
  "rock": [],
  "alternative rock": [
    "rock"
  ],
  "britpop": [
    "alternative rock"
  ],
  "post-britpop": [
    "britpop"
  ],
  "dream pop": [
    "alternative rock"
  ],
  "grunge": [
    "alternative rock"
  ],
  "post-grunge": [
    "grunge"
  ],
  "indie pop": [
    "alternative rock"
  ],
  "dunedin sound": [
    "indie pop"
  ],
  "twee pop": [
    "indie pop"
  ],
  "indie rock": [
    "alternative rock"
  ],
  "noise pop": [
    "alternative rock"
  ],
  "nu metal": [
    "alternative rock"
  ],
  "post-punk revival": [
    "alternative rock"
  ],
  "post-rock": [
    "alternative rock"
  ],
  "post-metal": [
    "post-rock",
    "heavy metal"
  ],
  "sadcore": [
    "alternative rock"
  ],
  "shoegaze": [
    "alternative rock"
  ],
  "slowcore": [
    "alternative rock"
  ],
  "art rock": [
    "rock"
  ],
  "beat music": [
    "rock"
  ],
  "chinese rock": [
    "rock"
  ],
  "christian rock": [
    "rock"
  ],
  "classic rock": [
    "rock"
  ],
  "dark cabaret": [
    "rock"
  ],
  "desert rock": [
    "rock"
  ],
  "experimental rock": [
    "rock"
  ],
  "folk rock": [
    "rock"
  ],
  "garage rock": [
    "rock"
  ],
  "glam rock": [
    "rock"
  ],
  "hard rock": [
    "rock"
  ],
  "heavy metal": [
    "rock"
  ],
  "alternative metal": [
    "heavy metal"
  ],
  "funk metal": [
    "alternative metal",
    "heavy metal"
  ],
  "black metal": [
    "heavy metal"
  ],
  "viking metal": [
    "black metal"
  ],
  "christian metal": [
    "heavy metal"
  ],
  "death metal": [
    "heavy metal"
  ],
  "death/doom": [
    "death metal"
  ],
  "goregrind": [
    "death metal"
  ],
  "melodic death metal": [
    "death metal"
  ],
  "old school death metal": [
    "death metal"
  ],
  "technical death metal": [
    "death metal"
  ],
  "doom metal": [
    "heavy metal"
  ],
  "epic doom metal": [
    "doom metal"
  ],
  "funeral doom": [
    "doom metal"
  ],
  "drone metal": [
    "heavy metal"
  ],
  "epic metal": [
    "heavy metal"
  ],
  "folk metal": [
    "heavy metal"
  ],
  "celtic metal": [
    "folk metal"
  ],
  "medieval metal": [
    "folk metal"
  ],
  "pagan metal": [
    "folk metal"
  ],
  "glam metal": [
    "heavy metal"
  ],
  "gothic metal": [
    "heavy metal"
  ],
  "industrial death metal": [
    "industrial metal"
  ],
  "metalcore": [
    "heavy metal"
  ],
  "deathcore": [
    "metalcore"
  ],
  "mathcore": [
    "metalcore"
  ],
  "djent": [
    "mathcore"
  ],
  "neoclassical metal": [
    "heavy metal"
  ],
  "power metal": [
    "heavy metal"
  ],
  "progressive power metal": [
    "power metal"
  ],
  "progressive metal": [
    "heavy metal"
  ],
  "sludge metal": [
    "heavy metal"
  ],
  "speed metal": [
    "heavy metal"
  ],
  "stoner rock": [
    "heavy metal"
  ],
  "stoner metal": [
    "stoner rock"
  ],
  "symphonic metal": [
    "heavy metal"
  ],
  "thrash metal": [
    "heavy metal"
  ],
  "crossover thrash": [
    "thrash metal"
  ],
  "groove metal": [
    "thrash metal"
  ],
  "progressive thrash metal": [
    "thrash metal"
  ],
  "teutonic thrash metal": [
    "thrash metal"
  ],
  "traditional heavy metal": [
    "heavy metal"
  ],
  "math rock": [
    "rock"
  ],
  "new wave": [
    "rock"
  ],
  "synthwave": [
    "new wave"
  ],
  "world fusion": [
    "new wave",
    "world music"
  ],
  "paisley underground": [
    "rock"
  ],
  "pop rock": [
    "rock"
  ],
  "post-punk": [
    "rock"
  ],
  "gothic rock": [
    "post-punk"
  ],
  "no wave": [
    "post-punk"
  ],
  "noise rock": [
    "post-punk"
  ],
  "power pop": [
    "rock"
  ],
  "progressive rock": [
    "rock"
  ],
  "canterbury scene": [
    "progressive rock"
  ],
  "krautrock": [
    "progressive rock"
  ],
  "new prog": [
    "progressive rock"
  ],
  "rock in opposition": [
    "progressive rock"
  ],
  "psychedelic rock": [
    "rock"
  ],
  "acid rock": [
    "psychedelic rock"
  ],
  "freakbeat": [
    "psychedelic rock"
  ],
  "neo-psychedelia": [
    "psychedelic rock"
  ],
  "raga rock": [
    "psychedelic rock"
  ],
  "punk rock": [
    "rock"
  ],
  "anarcho punk": [
    "punk rock"
  ],
  "crust punk": [
    "anarcho punk"
  ],
  "d-beat": [
    "crust punk"
  ],
  "art punk": [
    "punk rock"
  ],
  "christian punk": [
    "punk rock"
  ],
  "deathrock": [
    "punk rock"
  ],
  "deutschpunk": [
    "punk rock"
  ],
  "folk punk": [
    "punk rock"
  ],
  "celtic punk": [
    "folk punk"
  ],
  "gypsy punk": [
    "folk punk"
  ],
  "garage punk": [
    "punk rock"
  ],
  "grindcore": [
    "punk rock"
  ],
  "crustgrind": [
    "grindcore"
  ],
  "noisegrind": [
    "grindcore"
  ],
  "hardcore punk": [
    "punk rock"
  ],
  "post-hardcore": [
    "hardcore punk"
  ],
  "emo": [
    "post-hardcore"
  ],
  "screamo": [
    "emo"
  ],
  "powerviolence": [
    "hardcore punk"
  ],
  "street punk": [
    "hardcore punk"
  ],
  "thrashcore": [
    "hardcore punk"
  ],
  "horror punk": [
    "punk rock"
  ],
  "oi!": [
    "punk rock"
  ],
  "pop punk": [
    "punk rock"
  ],
  "psychobilly": [
    "punk rock"
  ],
  "riot grrrl": [
    "punk rock"
  ],
  "ska punk": [
    "punk rock"
  ],
  "ska-core": [
    "ska punk"
  ],
  "skate punk": [
    "punk rock"
  ],
  "rock and roll": [
    "rock"
  ],
  "southern rock": [
    "rock"
  ],
  "sufi rock": [
    "rock"
  ],
  "surf rock": [
    "rock"
  ],
  "visual kei": [
    "rock"
  ],
  "nagoya kei": [
    "visual kei"
  ],
  "reggae": [],
  "roots reggae": [
    "reggae"
  ],
  "reggae fusion": [
    "reggae"
  ],
  "reggae en español": [
    "reggae"
  ],
  "spanish reggae": [
    "reggae en español"
  ],
  "reggae 110": [
    "reggae en español"
  ],
  "reggae bultrón": [
    "reggae en español"
  ],
  "romantic flow": [
    "reggae en español"
  ],
  "lovers rock": [
    "reggae"
  ],
  "raggamuffin": [
    "reggae"
  ],
  "ragga": [
    "raggamuffin"
  ],
  "dancehall": [
    "reggae"
  ],
  "ska": [
    "reggae"
  ],
  "2 tone": [
    "ska"
  ],
  "rocksteady": [
    "ska"
  ],
  "dub": [
    "reggae"
  ],
  "soundtrack": [],
  "singer-songwriter": [],
  "cantautorato": [
    "singer-songwriter"
  ],
  "cantautor": [
    "singer-songwriter"
  ],
  "cantautora": [
    "singer-songwriter"
  ],
  "chanson": [
    "singer-songwriter"
  ],
  "canción de autor": [
    "singer-songwriter"
  ],
  "nueva canción": [
    "singer-songwriter"
  ],
  "world music": [],
  "world dub": [
    "world music"
  ],
  "worldbeat": [
    "world music"
  ]
}
export default parents
