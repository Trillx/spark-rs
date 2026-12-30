// Only replace known mistakes. In particular, a real word like "form", "its" or
// "well" stays as typed even when "from", "it's" or "we'll" might be intended.
const mistakes: Record<string, string> = {
  accommodate: "acommodate accomodate acommodate",
  actually: "actualy actully",
  address: "adress addres",
  addresses: "adresses",
  against: "aginst",
  already: "alredy",
  also: "aslo",
  and: "adn",
  appreciate: "apreciate",
  appointment: "apointment appoinment",
  are: "aer",
  attached: "atached attatched attched",
  attachment: "atachment attatchment attachement",
  attachments: "atachments attatchments attachements",
  available: "availabe avalable availible avaiable",
  because: "becouse becase becaus",
  before: "befor",
  believe: "belive",
  between: "betwen",
  business: "busines buisiness",
  calendar: "calandar calendr",
  can: "cna",
  colleague: "collegue colleage",
  committed: "commited",
  "couldn't": "couldnt",
  definitely: "definately definetly definitly defintely",
  "didn't": "didnt",
  different: "diferent diffrent",
  "doesn't": "doesnt",
  "don't": "dont",
  environment: "enviroment",
  especially: "especialy",
  experience: "experiance",
  forward: "foward",
  from: "frmo fomr",
  government: "goverment",
  great: "graet",
  happened: "happend",
  "hasn't": "hasnt",
  have: "haev hvae",
  "haven't": "havent",
  here: "ehre",
  how: "hwo",
  "I'm": "im",
  "I've": "ive",
  immediately: "immediatly imediately",
  important: "importent",
  information: "infomation",
  invoice: "invoce",
  "isn't": "isnt",
  just: "jsut",
  know: "knwo konw",
  maintenance: "maintainance maintenence",
  meeting: "meetng",
  message: "mesage messege",
  misspelled: "mispelled misspeled mispeled",
  misspelling: "mispelling misspeling mispeling",
  necessary: "necesary neccesary",
  occurrence: "occurence occurance",
  only: "onyl",
  opportunity: "oportunity oppurtunity",
  our: "oru",
  people: "peple",
  please: "plese pleae plase pleese",
  possible: "posible possable",
  probably: "probaly probaby propably",
  really: "realy",
  receive: "recive",
  received: "recived",
  receiving: "reciving",
  recommend: "recomend reccomend",
  regards: "reguards",
  remember: "remeber",
  reply: "repy",
  response: "responce",
  schedule: "shedule schedual scheduele",
  send: "sned",
  separate: "seperate",
  should: "shoud",
  "shouldn't": "shouldnt",
  sincerely: "sincerly",
  something: "somthing",
  sorry: "sory",
  spelling: "speling",
  successful: "succesful sucessful",
  that: "taht thta",
  the: "teh hte thhe tthe",
  them: "tehm",
  there: "tehre therre",
  they: "tehy thye",
  "they're": "theyre",
  this: "tihs thsi htis",
  tomorrow: "tomorow tommorow tomarrow",
  update: "upate",
  very: "verry",
  was: "wsa",
  "wasn't": "wasnt",
  "we've": "weve",
  Wednesday: "wensday wednsday wendesday",
  what: "waht whta",
  when: "wehn",
  where: "wher",
  which: "wich",
  with: "wiht wih wthi wtih",
  would: "woud",
  "wouldn't": "wouldnt",
  you: "yuo oyu",
  your: "yuor yoru",
  "you're": "youre",
  "you've": "youve",
};

// For longer words common in mail, also catch a pair of keys hit in the
// wrong order or a key hit twice. Keep this vocabulary narrow: adding
// "united", for example, could change "untied".
const vocabulary = new Set(`
  about accept access accommodate account acknowledge across actually additional address
  advance afternoon again against agreed agreement allowed almost already alternative always
  amount another answer anyone anything anytime apologize apology application applied
  appointment appreciate approval approve approved around arrangement arrangements arrival
  arrived asking assistance attach attached attachment attachments attend attention
  autocorrect automatically availability available beautiful because before believe benefit
  between booking budget business calendar called calling cancel cancelled careful change
  changed changes check client clients colleague coming comments committed communication
  company complete completed concern concerned conference confidence confirm confirmation
  connection contact contract convenient conversation correct correctly could current
  currently customer deadline decision definitely delivery department desktop detail details
  difference different difficult direct discount discuss discussion document documentation
  documents during earlier earliest early email emails employees ending enough environment
  especially estimate evening event everyone everything example excellent excited
  expectations expected experience family feedback final finally financial follow following
  forgot forwarded found friend friends further future getting given going government
  guarantee happened happy having heard hello helpful holiday however immediately important
  improvement include included including information instead interest interested interesting
  invitation invoice invoices issue issues journey knowledge language laptop latest leaders
  letter location looking maintenance manager materials meeting meetings message messages
  might misspelled misspelling mistake monthly morning necessary needed needs never notes
  notice number occurrence office online opening opportunity order organizations organizing
  original outstanding overdue package party payment payments people person personal phone
  place planning please possible preliminary pricing principal probably problem problems
  process product products professional progress project proposal provide public purchase
  quality question questions queue quick quickly quote ready really receipt receipts receive
  received receiving recent recommend reference regards reimbursement remember reminder
  reply report request requested require required respect respond responded response
  responses responsibility result results review right sales schedule scheduled second
  sending separate service share shared shipping should signature sincerely single solution
  someone something sorry sounds speaking special spelling standard starting statement
  status strategy subject success successful sufficient summary support taken taking talking
  testing thank thanks their think thought through times together tomorrow tracking training
  truly trying typing understand unexpected unfortunately until unusual update updated
  updates urgent useful voice waiting wanted website weekend weird welcome where whether
  which without wonderful wondering working workshop world worldwide would writing wrong
  yesterday
`.trim().split(/\s+/));

const corrections = new Map<string, string>();
for (const [word, typos] of Object.entries(mistakes)) {
  for (const typo of typos.split(" ")) corrections.set(typo, word);
}

function correction(typed: string) {
  const known = corrections.get(typed);
  if (known || typed.length < 5 || typed.length > 24 || vocabulary.has(typed)) return known;

  // A repeated letter in "includde" could mean "include" or "included" (last
  // two letters reversed). If two words fit, keep what the writer typed.
  let found: string | undefined;
  for (let i = 0; i + 1 < typed.length; i++) {
    const a = typed[i];
    const b = typed[i + 1];
    const word = typed.slice(0, i) + (a === b ? a : b + a) + typed.slice(i + 2);
    if (!vocabulary.has(word)) continue;
    if (found && found !== word) return;
    found = word;
  }
  return found;
}

/** The word ending at the caret, in one text node or the subject. Keep any closing punctuation. */
export function correctionAt(text: string, caret: number) {
  if (caret < text.length && !/\s/.test(text[caret])) return null;
  // Require the whole token. No parts of addresses, URLs, paths, @mentions or identifiers.
  const prefix = text.slice(Math.max(0, caret - 48), caret);
  const match = /(?:^|\s)[("“‘\[]*([A-Z]?[a-z]+)([.!"”’?)\]]*)$/.exec(prefix);
  if (!match || (match.index === 0 && caret > prefix.length)) return null;
  const [, typed, punctuation] = match;
  const word = correction(typed.toLowerCase());
  if (!word) return null;
  const fixed = /^[A-Z]/.test(typed) ? word[0].toUpperCase() + word.slice(1) : word;
  return { start: caret - typed.length - punctuation.length, replacement: fixed + punctuation };
}
