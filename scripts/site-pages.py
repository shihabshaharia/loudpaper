# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

"""Makes the website from site/index.html: the English page, /bn and /hi, with what search engines read.

    python3 scripts/site-pages.py OUT

Every English text below must still be in site/index.html. If one isn't, this stops, so that no half-translated page
is ever put online. The call in the demo stays in English: the app itself is in English.
"""
import html, importlib, json, pathlib, re, shutil, sys

whats_new = importlib.import_module("whats-new")

HOME = "https://loudpaper.oclasp.com/"
SITE = pathlib.Path(__file__).resolve().parent.parent / "site"

# English, Bangla, Hindi
TEXT = [
 ("<title>Loudpaper: voice typing and meeting notes for Mac, in Bangla, Hindi and English</title>",
  "<title>Loudpaper: Mac-এ বাংলা ভয়েস টাইপিং ও মিটিংয়ের নোট, সঙ্গে হিন্দি ও ইংরেজি</title>",
  "<title>Loudpaper: Mac पर हिन्दी वॉइस टाइपिंग और मीटिंग के नोट्स, साथ में बांग्ला और अंग्रेज़ी</title>"),
 ('content="Loudpaper: voice typing and meeting notes for Mac, in Bangla, Hindi and English"',
  'content="Loudpaper: Mac-এ বাংলা ভয়েস টাইপিং ও মিটিংয়ের নোট, সঙ্গে হিন্দি ও ইংরেজি"',
  'content="Loudpaper: Mac पर हिन्दी वॉइस टाइपिंग और मीटिंग के नोट्स, साथ में बांग्ला और अंग्रेज़ी"'),
 ("Free, open-source voice typing for Mac in Bangla, Hindi and English, plus meeting notes without a bot. It runs on your own Mac, and your voice never leaves it.",
  "Mac-এ ভয়েস টাইপিং করে বাংলা, হিন্দি ও ইংরেজি লিখুন, আর মিটিংয়ের নোট নিন কোনো বট ছাড়াই। ফ্রি ও ওপেন সোর্স। আপনার কণ্ঠ আপনার Mac-এর বাইরে যায় না।",
  "Mac पर वॉइस टाइपिंग से हिन्दी, बांग्ला और अंग्रेज़ी लिखें, और बिना किसी बॉट के मीटिंग के नोट्स पाएँ। मुफ़्त और ओपन सोर्स। आपकी आवाज़ आपके Mac से बाहर नहीं जाती।"),
 ("Hold a key, talk, and it types. In calls it takes the notes, and no bot joins. Free, open source, and your voice never leaves your Mac.",
  "একটা কি চেপে ধরে কথা বলুন, লেখা হয়ে যাবে। কলে নোটও নেয়, কোনো বট ছাড়াই। ফ্রি, ওপেন সোর্স, আর আপনার কণ্ঠ Mac-এর বাইরে যায় না।",
  "एक की दबाकर बोलें, और वह लिख देगा। कॉल में नोट्स भी लेता है, बिना किसी बॉट के। मुफ़्त, ओपन सोर्स, और आपकी आवाज़ Mac से बाहर नहीं जाती।"),
 ('"description":"Free, open-source voice typing for Mac in Bangla, Hindi and English, plus meeting notes without a bot."',
  '"description":"Mac-এ বাংলা, হিন্দি ও ইংরেজিতে ফ্রি ভয়েস টাইপিং, সঙ্গে বট ছাড়া মিটিংয়ের নোট।"',
  '"description":"Mac पर हिन्दी, बांग्ला और अंग्रेज़ी में मुफ़्त वॉइस टाइपिंग, साथ में बिना बॉट के मीटिंग नोट्स।"'),
 ('href="#try">Try it<', 'href="#try">দেখুন<', 'href="#try">आज़माएँ<'),
 ('href="#meetings">Meetings<', 'href="#meetings">মিটিং<', 'href="#meetings">मीटिंग<'),
 ('href="#privacy">Privacy<', 'href="#privacy">গোপনীয়তা<', 'href="#privacy">प्राइवेसी<'),
 ('href="#install">Install<', 'href="#install">ইনস্টল<', 'href="#install">इंस्टॉल<'),
 ('.dmg">Download<', '.dmg">ডাউনলোড<', '.dmg">डाउनलोड<'),
 ('.dmg">Download for Mac<', '.dmg">Mac-এর জন্য ডাউনলোড<', '.dmg">Mac के लिए डाउनलोड<'),
 ('</svg><span class="word">Star</span><span class="more"> on GitHub</span>', '</svg><span class="word">স্টার</span><span class="more"> দিন GitHub-এ</span>',
  '</svg><span class="word">स्टार</span><span class="more"> दें GitHub पर</span>'),
 ('Voice typing and <span data-word="meet">meeting notes</span> in <span data-word="bn">Bangla</span>, <span data-word="hi">Hindi</span> and <span data-word="en">English</span>',
  'ভয়েস টাইপিং ও <span data-word="meet">মিটিংয়ের নোট</span>, <span data-word="bn">বাংলা</span>, <span data-word="hi">হিন্দি</span> ও <span data-word="en">ইংরেজিতে</span>',
  'वॉइस टाइपिंग और <span data-word="meet">मीटिंग के नोट्स</span>, <span data-word="hi">हिन्दी</span>, <span data-word="bn">बांग्ला</span> और <span data-word="en">अंग्रेज़ी</span> में'),
 ("Hold a key and talk, and your words land wherever your cursor is. In a call, it takes the notes, and no bot joins. Your voice never leaves your Mac.",
  "একটা কি চেপে ধরে কথা বলুন, কার্সর যেখানে, লেখা সেখানেই বসে যাবে। কলে থাকলে নোট নেয়, কোনো বট যোগ দেয় না। আপনার কণ্ঠ আপনার Mac-এর বাইরে যায় না।",
  "एक की दबाकर बोलें, जहाँ कर्सर है, शब्द वहीं आ जाएँगे। कॉल में यह नोट्स लेता है, और कोई बॉट नहीं जुड़ता। आपकी आवाज़ आपके Mac से बाहर नहीं जाती।"),
 ('href="#ai-apps">AI apps<', 'href="#ai-apps">AI অ্যাপ<', 'href="#ai-apps">AI ऐप<'),
 ('aria-pressed="true">Voice typing</button>', 'aria-pressed="true">ভয়েস টাইপিং</button>', 'aria-pressed="true">वॉइस टाइपिंग</button>'),
 ('aria-pressed="false">Meeting notes</button>', 'aria-pressed="false">মিটিংয়ের নোট</button>', 'aria-pressed="false">मीटिंग के नोट्स</button>'),
 ("A made-up call, to show how it works.", "কলটা বানানো, কীভাবে কাজ করে তা দেখাতে।", "यह कॉल काल्पनिक है, सिर्फ़ दिखाने के लिए।"),
 ("Claude reads your notes only if you connect it.", "আপনি যুক্ত করলে তবেই Claude আপনার নোট পড়তে পারে।", "Claude आपके नोट्स तभी पढ़ता है जब आप उसे जोड़ें।"),
 ("'In a call, click this'", "'কলে থাকলে এখানে ক্লিক করুন'", "'कॉल में यहाँ क्लिक करें'"),
 ("'It writes down both sides'", "'দুই পক্ষের কথাই লেখে'", "'दोनों तरफ़ की बात लिखता है'"),
 ("'The notes write themselves'", "'নোট নিজে থেকেই তৈরি হয়'", "'नोट्स अपने आप बनते हैं'"),
 (">The notes write themselves<", ">নোট নিজে থেকেই তৈরি হয়<", ">नोट्स अपने आप बनते हैं<"),
 ("'Then ask about it'", "'তারপর জিজ্ঞেস করুন'", "'फिर इसके बारे में पूछें'"),
 ("<h3>Does a bot join my meetings?</h3>", "<h3>মিটিংয়ে কি কোনো বট যোগ দেয়?</h3>", "<h3>क्या मेरी मीटिंग में कोई बॉट जुड़ता है?</h3>"),
 ("No. Loudpaper listens to your microphone and your Mac’s own sound, so nobody new shows up in the call. Tell people you’re taking notes: many places require everyone’s agreement.",
  "না। Loudpaper আপনার মাইক্রোফোন আর Mac-এর নিজের শব্দ শোনে, তাই কলে নতুন কাউকে দেখা যায় না। নোট নিচ্ছেন, সেটা সবাইকে জানান: অনেক জায়গায় সবার সম্মতি লাগে।",
  "नहीं। Loudpaper आपका माइक्रोफ़ोन और Mac की अपनी आवाज़ सुनता है, इसलिए कॉल में कोई नया नहीं दिखता। सबको बताएँ कि आप नोट्स ले रहे हैं: कई जगहों पर सबकी सहमति ज़रूरी है।"),
 ("<h3>Which AI apps can read my notes?</h3>", "<h3>কোন কোন AI অ্যাপ আমার নোট পড়তে পারে?</h3>", "<h3>कौन से AI ऐप मेरे नोट्स पढ़ सकते हैं?</h3>"),
 ("Claude, Claude Code, Codex, Cursor, VS Code, OpenCode and Gemini CLI connect in a click, through MCP, and others by pasting their setup. They can read your notes and tick off an action item, nothing else, and only after you turn it on.",
  "Claude, Claude Code, Codex, Cursor, VS Code, OpenCode আর Gemini CLI এক ক্লিকে যুক্ত হয়, MCP দিয়ে। অন্য অ্যাপে সেটআপটা পেস্ট করলেই চলে। এরা শুধু আপনার নোট পড়তে আর কোনো কাজ হয়ে গেলে টিক দিতে পারে, তাও আপনি চালু করার পরেই।",
  "Claude, Claude Code, Codex, Cursor, VS Code, OpenCode और Gemini CLI एक क्लिक में जुड़ते हैं, MCP से। बाकी ऐप में सेटअप पेस्ट कर दें। वे सिर्फ़ आपके नोट्स पढ़ सकते हैं और पूरा हुआ काम टिक कर सकते हैं, और वह भी आपके चालू करने के बाद ही।"),
 ("title:'Loudpaper, voice typing and meeting notes for Mac'", "title:'Loudpaper: Mac-এ ভয়েস টাইপিং ও মিটিংয়ের নোট'", "title:'Loudpaper: Mac पर वॉइस टाइपिंग और मीटिंग के नोट्स'"),
 ("Free and open source, no account. Beta, for Apple silicon and macOS 26 or later.<",
  "ফ্রি ও ওপেন সোর্স, অ্যাকাউন্ট লাগে না। বেটা সংস্করণ, Apple silicon ও macOS 26 বা তার পরের জন্য।<",
  "मुफ़्त और ओपन सोर्स, अकाउंट की ज़रूरत नहीं। बीटा वर्शन, Apple silicon और macOS 26 या उसके बाद के लिए।<"),
 ("Loudpaper is a Mac app, so send yourself the link. Free and open source. Beta, for Apple silicon and macOS 26 or later.",
  "Loudpaper একটা Mac অ্যাপ, তাই লিংকটা নিজেকে পাঠিয়ে রাখুন। ফ্রি ও ওপেন সোর্স। বেটা সংস্করণ, Apple silicon ও macOS 26 বা তার পরের জন্য।",
  "Loudpaper एक Mac ऐप है, इसलिए लिंक ख़ुद को भेज लें। मुफ़्त और ओपन सोर्स। बीटा वर्शन, Apple silicon और macOS 26 या उसके बाद के लिए।"),
 ("small?'Send to Mac':'Send it to my Mac'", "small?'Mac-এ পাঠান':'আমার Mac-এ পাঠান'", "small?'Mac पर भेजें':'मेरे Mac पर भेजें'"),
 ("say('Link copied')", "say('লিংক কপি হয়েছে')", "say('लिंक कॉपी हो गया')"),
 ('aria-pressed="true">Bangla</button>', 'aria-pressed="true">বাংলা</button>', 'aria-pressed="true">बांग्ला</button>'),
 ('aria-pressed="false">Hindi</button>', 'aria-pressed="false">হিন্দি</button>', 'aria-pressed="false">हिन्दी</button>'),
 ('data-lang="en" aria-pressed="false">English</button>', 'data-lang="en" aria-pressed="false">ইংরেজি</button>', 'data-lang="en" aria-pressed="false">अंग्रेज़ी</button>'),
 ("name:'Bangla'", "name:'বাংলা'", "name:'बांग्ला'"), ("name:'Hindi'", "name:'হিন্দি'", "name:'हिन्दी'"),
 ("name:'English'", "name:'ইংরেজি'", "name:'अंग्रेज़ी'"),
 ("<small>You say</small>", "<small>আপনি বলছেন</small>", "<small>आप बोलते हैं</small>"),
 ("Try it: hold this key", "চেপে ধরে দেখুন", "दबाकर देखें"),
 ("'Hold it, and talk'", "'চেপে ধরে কথা বলুন'", "'दबाए रखें और बोलें'"),
 ("'Let go, and it’s typed'", "'ছেড়ে দিলেই লেখা হয়ে যাবে'", "'छोड़ते ही लिख जाएगा'"),
 ("'Hold this key'", "'এই কি চেপে ধরুন'", "'यह की दबाए रखें'"),
 ("'Keep holding'", "'ধরে রাখুন'", "'दबाए रखें'"), ("'Now let go'", "'এবার ছেড়ে দিন'", "'अब छोड़ दें'"),
 ("'Hold it down, don’t tap'", "'টোকা নয়, চেপে ধরে রাখুন'", "'टैप नहीं, दबाए रखें'"),
 ("'It typed what you’d said so far'", "'যতটুকু বলেছেন, ততটুকু লেখা হয়েছে'", "'जितना बोला, उतना लिख दिया'"),
 ("'Typed. Go again'", "'লেখা হয়েছে। আবার করুন'", "'लिख दिया। फिर से करें'"),
 ("A demo. This page doesn’t use your microphone.", "এটা ডেমো। এই পেজ আপনার মাইক্রোফোন ব্যবহার করে না।",
  "यह डेमो है। यह पेज आपका माइक्रोफ़ोन इस्तेमाल नहीं करता।"),
 ("<span>New message</span>", "<span>নতুন মেসেজ</span>", "<span>नया मैसेज</span>"),
 ("To: Maya", "প্রাপক: Maya", "प्रति: Maya"),
 ('class="lab">Bangla is typed in<', 'class="lab">বাংলা লেখা হবে<', 'class="lab">बांग्ला लिखी जाएगी<'),
 ("line.name+' is typed in'", "line.name+' লেখা হবে'", "line.name+' लिखी जाएगी'"),
 ("line.name+' letters'", "line.name+' হরফে'", "line.name+' अक्षरों में'"),
 (">Bangla letters<", ">বাংলা হরফে<", ">बांग्ला अक्षरों में<"), (">English letters<", ">ইংরেজি হরফে<", ">अंग्रेज़ी अक्षरों में<"),
 ("</b> Pasted<", "</b> লেখা হয়েছে<", "</b> लिख दिया<"),
 (">Pause</button>", ">থামান</button>", ">रोकें</button>"), ("d.paused?'Play':'Pause'", "d.paused?'চালান':'থামান'", "d.paused?'चलाएँ':'रोकें'"),
 ("film.button.textContent='Pause'", "film.button.textContent='থামান'", "film.button.textContent='रोकें'"),
 ("<h2>Meeting notes, and no bot in the call</h2>", "<h2>মিটিংয়ের নোট, কলে কোনো বট ছাড়াই</h2>", "<h2>मीटिंग के नोट्स, कॉल में कोई बॉट नहीं</h2>"),
 ("Loudpaper listens to your microphone and your Mac’s own sound. Watch one call, from start to finish.",
  "Loudpaper আপনার মাইক্রোফোন আর Mac-এর নিজের শব্দ শোনে। শুরু থেকে শেষ পর্যন্ত একটা কল দেখুন।",
  "Loudpaper आपका माइक्रोफ़ोन और Mac की अपनी आवाज़ सुनता है। शुरू से आख़िर तक एक कॉल देखें।"),
 ("<strong>A call starts</strong><span>It offers to take notes. One click.</span>",
  "<strong>কল শুরু হয়</strong><span>নোট নেবে কি না জিজ্ঞেস করে। এক ক্লিক।</span>",
  "<strong>कॉल शुरू होती है</strong><span>नोट्स लेने को पूछता है। बस एक क्लिक।</span>"),
 ("<strong>It writes it down</strong><span>Who said what, while you talk.</span>",
  "<strong>সব লিখে রাখে</strong><span>কথার সঙ্গে সঙ্গে, কে কী বলল।</span>",
  "<strong>सब लिखता जाता है</strong><span>बात के साथ-साथ, किसने क्या कहा।</span>"),
 ("<strong>You get a summary</strong><span>What was decided, and who does what.</span>",
  "<strong>সারাংশ পান</strong><span>কী ঠিক হলো, আর কে কী করবে।</span>",
  "<strong>सारांश मिलता है</strong><span>क्या तय हुआ, और कौन क्या करेगा।</span>"),
 ("<strong>Ask about it</strong><span>It answers from your notes.</span>",
  "<strong>প্রশ্ন করুন</strong><span>আপনার নোট থেকেই উত্তর দেয়।</span>",
  "<strong>सवाल पूछें</strong><span>जवाब आपके नोट्स से देता है।</span>"),
 ("It works in Google Meet, Slack and WhatsApp. Names come from Google Meet in Chrome or Arc, and from Slack. Elsewhere you see Speaker 1, 2 and 3, and click one to name it. What you said you’d do goes on a page of its own, to tick off. Summaries and answers are written on your Mac, by your own Claude Code or Codex, or by Google with your own Gemini key. Tell people you’re taking notes.",
  "Google Meet, Slack আর WhatsApp-এ কাজ করে। নাম আসে Chrome বা Arc-এর Google Meet থেকে, আর Slack থেকে। অন্য জায়গায় Speaker 1, 2, 3 দেখবেন, ক্লিক করে নাম দিতে পারেন। আপনি যা করবেন বলেছেন, তা আলাদা একটা পেজে থাকে, হয়ে গেলে টিক দিন। সারাংশ আর উত্তর লেখা হয় আপনার Mac-এ, আপনার নিজের Claude Code বা Codex দিয়ে, অথবা আপনার নিজের Gemini কি দিয়ে Google-এ। নোট নিচ্ছেন, সেটা সবাইকে জানিয়ে রাখুন।",
  "Google Meet, Slack और WhatsApp में काम करता है। नाम Chrome या Arc के Google Meet से और Slack से आते हैं। बाकी जगह Speaker 1, 2, 3 दिखता है, क्लिक करके नाम दे सकते हैं। आपने जो करने को कहा, वह एक अलग पेज पर रहता है, हो जाने पर टिक करें। सारांश और जवाब आपके Mac पर, आपके अपने Claude Code या Codex से, या आपकी अपनी Gemini की से Google पर लिखे जाते हैं। सबको बताएँ कि आप नोट्स ले रहे हैं।"),
 ("<h2>Banglish in chats, Bangla in documents</h2>", "<h2>চ্যাটে বাংলিশ, ডকুমেন্টে বাংলা</h2>", "<h2>चैट में हिंग्लिश, डॉक्यूमेंट में हिन्दी</h2>"),
 ("Pick the letters for each app. Say the same thing in both, and each gets it the way you’d write it there.",
  "কোন অ্যাপে কোন হরফ, আপনি ঠিক করবেন। একই কথা দুই জায়গায় বলুন, যেখানে যেমন লেখেন তেমনই লেখা হবে।",
  "किस ऐप में कौन से अक्षर, यह आप चुनें। एक ही बात दोनों जगह बोलें, हर जगह वैसे ही लिखी जाएगी जैसे आप वहाँ लिखते हैं।"),
 ("Hindi works the same way, in Hindi letters or Hinglish. Neither has punctuation yet. English does.",
  "হিন্দিও একইভাবে কাজ করে, হিন্দি হরফে বা হিংলিশে। বাংলা ও হিন্দিতে এখনো দাঁড়ি-কমা বসে না, ইংরেজিতে বসে।",
  "यहाँ उदाहरण बांग्ला में है। हिन्दी भी इसी तरह चलती है, हिन्दी अक्षरों में या हिंग्लिश में। दोनों में अभी विराम चिह्न नहीं लगते, अंग्रेज़ी में लगते हैं।"),
 ("<span>Chat</span>", "<span>চ্যাট</span>", "<span>चैट</span>"), ("<span>Document</span>", "<span>ডকুমেন্ট</span>", "<span>डॉक्यूमेंट</span>"),
 (">In this app<", ">এই অ্যাপে<", ">इस ऐप में<"),
 ("<h2>Long thought? Let go of the keys</h2>", "<h2>অনেক কথা? কি ছেড়ে দিন</h2>", "<h2>लंबी बात? की छोड़ दें</h2>"),
 ("Press Fn and Space, and it keeps listening while you walk around. Press Fn again when you’re done, and all of it is typed at once.",
  "Fn আর Space চাপুন, হেঁটে হেঁটে কথা বললেও শুনতে থাকবে। শেষ হলে আবার Fn চাপুন, সবটা একবারে লেখা হয়ে যাবে।",
  "Fn और Space दबाएँ, फिर चलते-फिरते बोलें, वह सुनता रहेगा। पूरा होने पर फिर Fn दबाएँ, सब एक साथ लिख जाएगा।"),
 ("<h2>Ask Claude about your meetings</h2>", "<h2>মিটিং নিয়ে Claude-কে জিজ্ঞেস করুন</h2>", "<h2>मीटिंग के बारे में Claude से पूछें</h2>"),
 ("Connect Claude, Codex or Cursor in a click, then ask it there: “What did I agree to do in my meetings this week?” It finds the answer in your notes.",
  "এক ক্লিকে Claude, Codex বা Cursor যুক্ত করুন, তারপর সেখানেই জিজ্ঞেস করুন: “এই সপ্তাহের মিটিংয়ে আমি কী কী করব বলেছি?” উত্তরটা আপনার নোট থেকেই খুঁজে দেয়।",
  "एक क्लिक में Claude, Codex या Cursor जोड़ें, फिर वहीं पूछें: “इस हफ़्ते की मीटिंग में मैंने क्या-क्या करने का वादा किया?” जवाब वह आपके नोट्स में ढूँढता है।"),
 ("Or stay in Loudpaper: type or say your question there. If you have Claude Code or Codex, it can answer and write your summaries, on the plan you already have.",
  "চাইলে Loudpaper-এই থাকুন: প্রশ্নটা লিখুন বা মুখে বলুন। Claude Code বা Codex থাকলে সেটাই উত্তর দিতে আর সারাংশ লিখতে পারে, আপনার এখনকার প্ল্যানেই।",
  "या Loudpaper में ही रहें: सवाल लिखें या बोलें। Claude Code या Codex हो, तो वही जवाब दे सकता है और सारांश लिख सकता है, आपके मौजूदा प्लान पर ही।"),
 ("It’s off until you turn it on. What an app reads leaves your Mac and goes to its maker.",
  "আপনি চালু না করলে এটা বন্ধ থাকে। কোনো অ্যাপ যা পড়ে, তা আপনার Mac থেকে সেই অ্যাপের নির্মাতার কাছে যায়।",
  "जब तक आप चालू न करें, यह बंद रहता है। कोई ऐप जो पढ़ता है, वह आपके Mac से उसे बनाने वाली कंपनी के पास जाता है।"),
 ("<h2>What leaves your Mac</h2>", "<h2>Mac-এর বাইরে কী যায়</h2>", "<h2>Mac से बाहर क्या जाता है</h2>"),
 ("Speech is turned into text on your Mac. After the speech models have downloaded, voice typing works with no internet.",
  "কথা থেকে লেখা হয় আপনার Mac-এই। স্পিচ মডেল একবার ডাউনলোড হয়ে গেলে ভয়েস টাইপিং ইন্টারনেট ছাড়াই চলে।",
  "बोली हुई बात आपके Mac पर ही लिखी जाती है। स्पीच मॉडल एक बार डाउनलोड हो जाएँ, तो वॉइस टाइपिंग बिना इंटरनेट के चलती है।"),
 ("<dt>Your voice</dt><dd><b>Never.</b> No recording is sent anywhere.</dd>",
  "<dt>আপনার কণ্ঠ</dt><dd><b>কখনোই না।</b> কোনো রেকর্ডিং কোথাও পাঠানো হয় না।</dd>",
  "<dt>आपकी आवाज़</dt><dd><b>कभी नहीं।</b> कोई रिकॉर्डिंग कहीं नहीं भेजी जाती।</dd>"),
 ("<dt>What you type by voice</dt><dd><b>Only if you choose.</b> It goes to the app your cursor is in. If you pick Gemini to tidy your grammar, the text goes to Google first.</dd>",
  "<dt>ভয়েস টাইপিংয়ে যা লেখেন</dt><dd><b>শুধু আপনি চাইলে।</b> কার্সর যে অ্যাপে, লেখা সেখানেই যায়। ব্যাকরণ ঠিক করতে Gemini বেছে নিলে লেখাটা আগে Google-এ যায়।</dd>",
  "<dt>वॉइस टाइपिंग से जो लिखते हैं</dt><dd><b>सिर्फ़ अगर आप चाहें।</b> जिस ऐप में कर्सर है, लिखा हुआ वहीं जाता है। व्याकरण ठीक करने के लिए Gemini चुनें, तो लिखा हुआ पहले Google पर जाता है।</dd>"),
 ("<dt>Your meetings’ words</dt><dd><b>Only if you choose.</b> Summaries can be written on your Mac. If you choose Gemini, Claude or Codex for them, the words go to Google, Anthropic or OpenAI. AI apps read them only if you connect them.</dd>",
  "<dt>মিটিংয়ের কথাগুলো</dt><dd><b>শুধু আপনি চাইলে।</b> সারাংশ আপনার Mac-এই লেখা যায়। এর জন্য Gemini, Claude বা Codex বেছে নিলে কথাগুলো Google, Anthropic বা OpenAI-এর কাছে যায়। AI অ্যাপ পড়তে পারে শুধু আপনি যুক্ত করলে।</dd>",
  "<dt>मीटिंग की बातें</dt><dd><b>सिर्फ़ अगर आप चाहें।</b> सारांश आपके Mac पर ही लिखा जा सकता है। इसके लिए Gemini, Claude या Codex चुनें, तो बातें Google, Anthropic या OpenAI के पास जाती हैं। AI ऐप तभी पढ़ते हैं जब आप उन्हें जोड़ें।</dd>"),
 ("<dt>Looking for a new version</dt><dd><b>Once a day.</b> It asks GitHub, which counts it, so we know about how many Macs use Loudpaper. Nothing about you is sent. You can turn it off.</dd>",
  "<dt>নতুন সংস্করণ খোঁজা</dt><dd><b>দিনে একবার।</b> GitHub-এ দেখে নেয়, আর GitHub সেটা গোনে, তাই মোটামুটি কতগুলো Mac-এ Loudpaper চলে তা জানা যায়। আপনার সম্পর্কে কিছুই পাঠায় না। চাইলে বন্ধ করতে পারেন।</dd>",
  "<dt>नया वर्शन देखना</dt><dd><b>दिन में एक बार।</b> GitHub पर देखता है, और GitHub इसे गिनता है, जिससे पता चलता है कि लगभग कितने Mac पर Loudpaper चलता है। आपके बारे में कुछ नहीं भेजता। चाहें तो बंद कर सकते हैं।</dd>"),
 ("<h2>Install it your way</h2>", "<h2>যেভাবে সুবিধা, ইনস্টল করুন</h2>", "<h2>जैसे आसान लगे, इंस्टॉल करें</h2>"),
 ("<h3>Download the app</h3>", "<h3>অ্যাপটা ডাউনলোড করুন</h3>", "<h3>ऐप डाउनलोड करें</h3>"),
 ("Open the file and drag Loudpaper into Applications.",
  "ফাইলটা খুলে Loudpaper-কে Applications-এ টেনে আনুন।", "फ़ाइल खोलें और Loudpaper को Applications में खींचकर डालें।"),
 ("Open Loudpaper. macOS says it can’t check the app. Click Done.",
  "Loudpaper খুলুন। macOS বলবে, অ্যাপটা যাচাই করতে পারছে না। Done-এ ক্লিক করুন।",
  "Loudpaper खोलें। macOS कहेगा कि वह ऐप की जाँच नहीं कर सकता। Done पर क्लिक करें।"),
 ("In System Settings, open Privacy &amp; Security, scroll down and click Open Anyway.",
  "System Settings-এ Privacy &amp; Security খুলুন, নিচে নেমে Open Anyway-তে ক্লিক করুন।",
  "System Settings में Privacy &amp; Security खोलें, नीचे जाएँ और Open Anyway पर क्लिक करें।"),
 ("<h3>Or use one line in Terminal</h3>", "<h3>অথবা Terminal-এ এক লাইন</h3>", "<h3>या Terminal में एक लाइन</h3>"),
 ('aria-label="Copy the line" title="Copy the line"', 'aria-label="লাইনটা কপি করুন" title="লাইনটা কপি করুন"', 'aria-label="लाइन कॉपी करें" title="लाइन कॉपी करें"'),
 ("copied.textContent='Copied'", "copied.textContent='কপি হয়েছে'", "copied.textContent='कॉपी हो गया'"),
 ("copied.textContent='Press ⌘C'", "copied.textContent='⌘C চাপুন'", "copied.textContent='⌘C दबाएँ'"),
 ("Open the Terminal app, paste the line and press Return.",
  "Terminal অ্যাপ খুলে লাইনটা পেস্ট করুন, তারপর Return চাপুন।", "Terminal ऐप खोलें, लाइन पेस्ट करें और Return दबाएँ।"),
 ('Loudpaper opens by itself. No password, and no Open Anyway. <a href="/install.sh">Read what it does</a>.',
  'Loudpaper নিজে থেকেই খুলবে। পাসওয়ার্ড লাগে না, Open Anyway-ও না। <a href="/install.sh">এটা কী করে দেখুন</a>।',
  'Loudpaper अपने आप खुल जाएगा। न पासवर्ड चाहिए, न Open Anyway। <a href="/install.sh">देखें यह क्या करता है</a>।'),
 ("Then pick your languages, and their speech models download: English 830 MB, Bangla 268 MB, Hindi 1.3 GB. You need about 4 GB free, or 8 GB to have summaries written on your Mac. New versions come by themselves.",
  "এরপর ভাষা বেছে নিন, সেই ভাষার স্পিচ মডেল ডাউনলোড হবে: ইংরেজি 830 MB, বাংলা 268 MB, হিন্দি 1.3 GB। প্রায় 4 GB জায়গা খালি লাগবে, আর Mac-এই সারাংশ লেখাতে চাইলে 8 GB। নতুন সংস্করণ নিজে থেকেই আসে।",
  "फिर अपनी भाषाएँ चुनें, उनके स्पीच मॉडल डाउनलोड होंगे: अंग्रेज़ी 830 MB, बांग्ला 268 MB, हिन्दी 1.3 GB। लगभग 4 GB खाली जगह चाहिए, और Mac पर ही सारांश लिखवाने हों तो 8 GB। नए वर्शन अपने आप आते हैं।"),
 ("<h2>Questions</h2>", "<h2>প্রশ্ন ও উত্তর</h2>", "<h2>सवाल-जवाब</h2>"),
 ("<h3>Is Loudpaper free?</h3>", "<h3>Loudpaper কি ফ্রি?</h3>", "<h3>क्या Loudpaper मुफ़्त है?</h3>"),
 ("Yes, and the code is open for anyone to read. If you use Claude, Codex or Gemini for summaries, that’s your own plan or key, with its maker’s prices and limits.",
  "হ্যাঁ, আর এর কোড সবার জন্য খোলা। সারাংশের জন্য Claude, Codex বা Gemini ব্যবহার করলে সেটা আপনার নিজের প্ল্যান বা কি, তাদের দাম ও সীমা অনুযায়ী।",
  "हाँ, और इसका कोड सबके लिए खुला है। सारांश के लिए Claude, Codex या Gemini इस्तेमाल करें तो वह आपका अपना प्लान या की है, उनके दाम और सीमाओं के साथ।"),
 ("<h3>Can I type Bangla by voice on a Mac?</h3>", "<h3>Mac-এ কি বাংলা ভয়েস টাইপিং করা যায়?</h3>", "<h3>क्या Mac पर हिन्दी वॉइस टाइपिंग कर सकते हैं?</h3>"),
 ("Yes, in any app where you can type. Choose Bangla letters or English letters. Bijoy fonts such as SutonnyMJ aren’t supported yet.",
  "হ্যাঁ, যে অ্যাপে টাইপ করা যায় সেখানেই। বাংলা হরফ বা ইংরেজি হরফ বেছে নিন। SutonnyMJ-র মতো বিজয় ফন্টে এখনো কাজ করে না।",
  "हाँ, जिस ऐप में टाइप कर सकते हैं उसमें। हिन्दी अक्षर या अंग्रेज़ी अक्षर चुनें। Kruti Dev जैसे पुराने फ़ॉन्ट अभी नहीं चलते।"),
 ("<h3>Does it understand Hinglish and Banglish?</h3>", "<h3>এটা কি বাংলিশ আর হিংলিশ বোঝে?</h3>", "<h3>क्या यह हिंग्लिश और बांग्लिश समझता है?</h3>"),
 ("It can write Hindi and Bangla in English letters. Mixing languages inside one sentence is less reliable than keeping to one.",
  "বাংলা আর হিন্দি ইংরেজি হরফে লিখতে পারে। তবে এক বাক্যে দুই ভাষা মেশালে ভুল বেশি হয়, এক ভাষায় বললে ভালো কাজ করে।",
  "यह हिन्दी और बांग्ला को अंग्रेज़ी अक्षरों में लिख सकता है। पर एक ही वाक्य में दो भाषाएँ मिलाने पर ग़लतियाँ ज़्यादा होती हैं।"),
 ("<h3>Does it work offline?</h3>", "<h3>ইন্টারনেট ছাড়া চলে?</h3>", "<h3>क्या यह बिना इंटरनेट के चलता है?</h3>"),
 ("Voice typing does, once the speech models are on your Mac. So do meeting notes, and summaries if you have them written on your Mac.",
  "স্পিচ মডেল Mac-এ নামানো থাকলে ভয়েস টাইপিং চলে। মিটিংয়ের নোটও চলে, আর Mac-এই সারাংশ লেখালে সেটাও।",
  "स्पीच मॉडल Mac पर आ जाएँ तो वॉइस टाइपिंग चलती है। मीटिंग के नोट्स भी, और Mac पर ही लिखे जाने वाले सारांश भी।"),
 ("<h3>Does it run on Windows, iPhone or an Intel Mac?</h3>", "<h3>Windows, iPhone বা Intel Mac-এ চলে?</h3>", "<h3>क्या यह Windows, iPhone या Intel Mac पर चलता है?</h3>"),
 ("Not now. It needs a Mac with Apple silicon, M1 or newer, and macOS 26 or later.",
  "এখন না। Apple silicon-এর Mac লাগবে, M1 বা তার পরের, সঙ্গে macOS 26 বা তার পরের সংস্করণ।",
  "अभी नहीं। Apple silicon वाला Mac चाहिए, M1 या उससे नया, और macOS 26 या उसके बाद का।"),
 ("<h3>How finished is it?</h3>", "<h3>অ্যাপটা কতটা তৈরি?</h3>", "<h3>ऐप कितना तैयार है?</h3>"),
 ("It’s a beta, used for real on one Mac so far. Summaries can get things wrong, and names of speakers are often missing. Please <a",
  "এটা বেটা সংস্করণ, এ পর্যন্ত সত্যিকারের কাজে একটা Mac-এই ব্যবহার হয়েছে। সারাংশে ভুল থাকতে পারে, আর বক্তার নাম প্রায়ই পাওয়া যায় না। কিছু না চললে <a",
  "यह बीटा वर्शन है, अब तक असली काम में एक ही Mac पर इस्तेमाल हुआ है। सारांश में ग़लतियाँ हो सकती हैं, और बोलने वालों के नाम अक्सर नहीं मिलते। कुछ न चले तो <a"),
 (">report what breaks</a>.", ">আমাদের জানান</a>।", ">हमें बताएँ</a>।"),
 ("<h2>Like it? Give it a star</h2>", "<h2>ভালো লেগেছে? একটা স্টার দিন</h2>", "<h2>पसंद आया? एक स्टार दें</h2>"),
 ("Loudpaper is free, and there are no ads for it. Stars on GitHub are how other people who speak Bangla and Hindi come across it.",
  "Loudpaper ফ্রি, এর কোনো বিজ্ঞাপনও নেই। GitHub-এর স্টার দেখেই বাংলা ও হিন্দিভাষী অন্যরা এটা খুঁজে পান।",
  "Loudpaper मुफ़्त है, और इसका कोई विज्ञापन नहीं है। GitHub के स्टार से ही हिन्दी और बांग्ला बोलने वाले दूसरे लोग इस तक पहुँचते हैं।"),
 ("Star Loudpaper on GitHub</a>", "GitHub-এ স্টার দিন</a>", "GitHub पर स्टार दें</a>"),
 ("Opens GitHub. Click Star at the top of the page there. You need a free account.",
  "GitHub খুলবে। পেজের ওপরে Star-এ ক্লিক করুন। একটা ফ্রি অ্যাকাউন্ট লাগবে।",
  "GitHub खुलेगा। पेज के ऊपर Star पर क्लिक करें। मुफ़्त अकाउंट चाहिए।"),
 ("<h2>Say it instead</h2>", "<h2>না লিখে, বলে ফেলুন</h2>", "<h2>टाइप नहीं, बोल दें</h2>"),
 ('Loudpaper is made by <a href="https://www.oclasp.com/">Oclasp</a>', 'Loudpaper বানিয়েছে <a href="https://www.oclasp.com/">Oclasp</a>',
  'Loudpaper को <a href="https://www.oclasp.com/">Oclasp</a> ने बनाया है'),
 (">What’s new</a>", ">নতুন কী (ইংরেজিতে)</a>", ">नया क्या है (अंग्रेज़ी में)</a>"),
 ('<a href="/privacy">Privacy</a>', '<a href="/privacy">গোপনীয়তা (ইংরেজিতে)</a>', '<a href="/privacy">प्राइवेसी (अंग्रेज़ी में)</a>'),
 (">Source code</a>", ">সোর্স কোড</a>", ">सोर्स कोड</a>"), (">AGPL v3 licence</a>", ">AGPL v3 লাইসেন্স</a>", ">AGPL v3 लाइसेंस</a>"),
 (">Report a problem</a>", ">সমস্যা জানান</a>", ">समस्या बताएँ</a>"),
]
# visits are counted by Vercel, without cookies; the page says so in its footer
COUNT = '''<script>window.va=window.va||function(){(window.vaq=window.vaq||[]).push(arguments)};</script>
<script defer src="/_vercel/insights/script.js"></script>
'''
COUNTED = {"en": "This site counts visits, without cookies", "bn": "এই সাইট কুকি ছাড়াই ভিজিট গোনে",
           "hi": "यह साइट बिना कुकी के विज़िट गिनती है"}
FONT = {"bn": "Noto Serif Bengali", "hi": "Noto Serif Devanagari"}
NAMES = {"en": "English", "bn": "বাংলা", "hi": "हिन्दी"}


def address(lang):
    return HOME if lang == "en" else HOME + lang


def page(source, lang):
    out = source
    if lang != "en":
        at = 1 if lang == "bn" else 2
        for row in sorted(TEXT, key=lambda row: -len(row[0])):
            if row[0] not in source:
                sys.exit(f"no longer in site/index.html: {row[0][:90]}")
            out = out.replace(row[0], row[at])
        out = out.replace('<html lang="en">', f'<html lang="{lang}">', 1)
        out = out.replace(HOME, address(lang)).replace(address(lang) + "social.png", HOME + "social.png").replace(address(lang) + "install.sh", HOME + "install.sh")
        out = out.replace('href="#"', f'href="/{lang}"', 1)
        font = FONT[lang]
        # these letters stand taller than Latin ones, and break when they're squeezed together
        out = out.replace("</head>",
            f'<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family={font.replace(" ", "+")}:wght@500;600&display=swap">\n'
            f'<style>h1,h2{{font-family:Besley,"{font}",Georgia,serif;letter-spacing:0;line-height:1.3}}h1{{line-height:1.28;font-size:clamp(2.2rem,5.4vw,4.7rem)}}'
            f'.steps4 strong,.way h3,.qa h3{{line-height:1.4}}.way h3{{letter-spacing:0}}</style>\n</head>', 1)
    if f"curl -fsSL {HOME}install.sh | sh</code>" not in out:
        sys.exit(f"the line that installs it is wrong in {lang}")
    asked = re.findall(r"<details[^>]*><summary><h3>(.*?)</h3></summary><p>(.*?)</p></details>", out)
    if len(asked) < 5:
        sys.exit("the questions weren't found")
    plain = lambda s: html.unescape(re.sub(r"<[^>]+>", "", s))
    faq = {"@context": "https://schema.org", "@type": "FAQPage", "inLanguage": lang, "mainEntity": [
        {"@type": "Question", "name": plain(q), "acceptedAnswer": {"@type": "Answer", "text": plain(a)}} for q, a in asked]}
    others = "".join(f'<link rel="alternate" hreflang="{l}" href="{address(l)}">\n' for l in NAMES)
    others += f'<link rel="alternate" hreflang="x-default" href="{HOME}">\n'
    out = out.replace("</head>", others + '<script type="application/ld+json">' + json.dumps(faq, ensure_ascii=False) + "</script>\n</head>", 1)
    links = "".join(f'<a href="{address(l).replace(HOME, "/")}" lang="{l}" hreflang="{l}">{n}</a>' for l, n in NAMES.items() if l != lang)
    # the page's own footer is the last one: the demo's window has one too
    body, end = out.rsplit("</footer>", 1)
    out = body + links + f"<span>{COUNTED[lang]}</span></footer>" + end
    out = out.replace("</head>", COUNT + "</head>", 1)
    return re.sub(r'<meta name="claude:search"[^>]*>\n', "", out).replace('"logos/', '"/logos/').replace('href="icon.svg"', 'href="/icon.svg"')


def plain_page(source, at, heading, title, about, main):
    """A page of words, in English, with the landing page's own colours and letters."""
    colours = re.search(r"/\* the colours of .*?(?=/\* paper and windows)", source, re.S)[0]
    fonts = re.search(r'<link rel="preconnect".*?display=swap">', source, re.S)[0]
    return f"""<!DOCTYPE html>
<!-- SPDX-FileCopyrightText: 2026 Shihab Shaharia -->
<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<meta name="description" content="{about}">
<link rel="canonical" href="{HOME}{at}">
<link rel="icon" href="/icon.svg" type="image/svg+xml">
<meta property="og:title" content="{title}">
<meta property="og:description" content="{about}">
<meta property="og:image" content="{HOME}social.png">
{fonts}
<style>
{colours}*{{box-sizing:border-box;min-width:0}}
body{{margin:0;background:var(--page);color:var(--ink);font:400 1.0625rem/1.55 "Hanken Grotesk",system-ui,sans-serif;overflow-wrap:break-word}}
h1,h2{{font-family:Besley,Georgia,serif;font-weight:600;letter-spacing:-.028em;margin:0;text-wrap:balance}}
h1{{font-size:clamp(2.4rem,6.5vw,4.5rem);line-height:1.06}}h2{{font-size:2rem;line-height:1.1}}p,ul{{margin:0}}
a{{color:inherit;text-underline-offset:3px}}:focus-visible{{outline:3px solid currentColor;outline-offset:3px;border-radius:8px}}
nav,main,.foot{{width:min(1000px,100% - 40px);margin:auto}}
nav{{display:flex;align-items:center;justify-content:space-between;gap:20px;padding:20px 0;font-weight:500}}
nav a{{text-decoration:none;padding:10px 0}}nav a:hover{{text-decoration:underline}}nav a:first-child{{font:600 1.4375rem/1 Besley,Georgia,serif}}
.top{{background:var(--gold);color:#1c0d1a}}.top h1{{width:min(1000px,100% - 40px);margin:auto;padding:clamp(28px,6vw,72px) 0 clamp(36px,6vw,72px)}}
section{{display:grid;grid-template-columns:220px minmax(0,1fr);gap:16px 40px;padding:clamp(32px,5vw,56px) 0;border-top:1px solid var(--line)}}
section:first-child{{border:0}}section header p{{margin-top:6px;color:var(--quiet)}}
table{{width:100%;border-collapse:collapse}}td{{padding:12px 0;border-bottom:1px solid var(--line);vertical-align:top;color:var(--body)}}td:first-child{{width:34%;padding-right:20px;color:var(--ink);font-weight:600}}tr:last-child td{{border:0}}
.says{{display:grid;gap:14px;max-width:62ch;color:var(--body)}}ul{{padding:0;list-style:none;display:grid;gap:14px;max-width:62ch;color:var(--body)}}strong{{color:var(--ink);font-weight:600}}
.foot{{display:flex;flex-wrap:wrap;gap:8px 24px;padding:28px 0 40px;border-top:1px solid var(--line);color:var(--quiet);font-size:.9375rem}}
@media(max-width:700px){{section{{grid-template-columns:minmax(0,1fr)}}}}
</style>
{COUNT}</head>
<body>
<div class="top"><nav aria-label="Main"><a href="/">Loudpaper</a><a href="https://github.com/shihabshaharia/loudpaper/releases">Download</a></nav><h1>{heading}</h1></div>
<main>
{main}</main>
<footer class="foot"><span>© 2026 Shihab Shaharia</span><a href="/new">What’s new</a><a href="/privacy">Privacy</a><a href="https://github.com/shihabshaharia/loudpaper">Source code</a><a href="https://github.com/shihabshaharia/loudpaper/issues">Report a problem</a><span>{COUNTED["en"]}</span></footer>
</body>
</html>
"""


def new_page(source):
    """/new: every version in CHANGELOG.md."""
    versions = ""
    for name, date, _, lines in whats_new.out():
        rows = "".join(f"<li>{whats_new.marked(line)}</li>" for line in lines)
        versions += f'<section id="v{name}"><header><h2>{name}</h2><p>{date}</p></header><ul>{rows}</ul></section>\n'
    about = "Every version of Loudpaper, newest first: what changed in the free Mac app for voice typing and meeting notes."
    return plain_page(source, "new", "What’s new", "What’s new in Loudpaper", about, versions)


def privacy_page(source):
    """/privacy: site/privacy.html, which the Microsoft Store asks for too."""
    about = "What Loudpaper keeps on your computer, what can leave it and when, and how to delete it all."
    return plain_page(source, "privacy", "Privacy", "Privacy: what Loudpaper keeps and sends", about, (SITE / "privacy.html").read_text())


def main():
    to = pathlib.Path(sys.argv[1])
    to.mkdir(parents=True, exist_ok=True)
    source = (SITE / "index.html").read_text()
    for lang in NAMES:
        (to / ("index.html" if lang == "en" else f"{lang}.html")).write_text(page(source, lang))
    (to / "new.html").write_text(new_page(source))
    (to / "privacy.html").write_text(privacy_page(source))
    for name in ["icon.svg", "robots.txt", "llms.txt", "vercel.json", "install.sh"]:
        shutil.copy(SITE / name, to / name)
    shutil.copy(SITE.parent / "docs/pictures/social.png", to / "social.png")
    shutil.copytree(SITE / "logos", to / "logos", dirs_exist_ok=True)
    each = "".join(f'<xhtml:link rel="alternate" hreflang="{l}" href="{address(l)}"/>' for l in NAMES)
    (to / "sitemap.xml").write_text('<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" '
        'xmlns:xhtml="http://www.w3.org/1999/xhtml">\n' + "".join(f"<url><loc>{address(l)}</loc>{each}</url>\n" for l in NAMES) + f"<url><loc>{HOME}new</loc></url>\n<url><loc>{HOME}privacy</loc></url>\n" + "</urlset>\n")


main()
