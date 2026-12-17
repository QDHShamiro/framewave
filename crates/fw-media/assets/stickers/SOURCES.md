# Sticker sources

Made by `scripts/update_stickers.py build`; do not edit by hand. SVGs are
minified (comments, XML declarations and whitespace removed; Illustrator
exports also lose their DOCTYPE, whose entities are written out, and their
private `<i:aipgf>` data). The drawing data is unchanged.

| Bundle file | Source | Version | SHA-256 of the download |
|---|---|---|---|
| lucide.json (2199 icons), lucide-aliases.json (325 old names) | https://github.com/lucide-icons/lucide/releases/download/1.94.0/lucide-icons-1.94.0.zip | Lucide 1.94.0 | `2a80d8b60eb70fb62990c8fe4d36252b793df57ebf7a22da5516aba4ea057c05` |
| LICENSE-lucide.txt | https://raw.githubusercontent.com/lucide-icons/lucide/1.94.0/LICENSE | Lucide 1.94.0 | `b495047bd93a9b06913511076f504daba17d5bbeb3e0650f3bb53a4220329c57` |
| noto.json (381 emoji) | https://raw.githubusercontent.com/googlefonts/noto-emoji/3f09871afd5de7289104b2feb6192f5c196af32a/2D/svg/emoji_u<code>.svg | noto-emoji commit `3f09871afd5de7289104b2feb6192f5c196af32a` | per file below |
| LICENSE-noto.txt | https://raw.githubusercontent.com/googlefonts/noto-emoji/3f09871afd5de7289104b2feb6192f5c196af32a/2D/svg/LICENSE, plus the Apache-2.0 text from LICENSE-APACHE | noto-emoji commit `3f09871afd5de7289104b2feb6192f5c196af32a` | `611ceab36dae96644ca84e8ace6873821790192bf6f73b0d0624a21b24b4b332` |
| emoji-names.json (3963 names) | https://www.unicode.org/Public/18.0.0/emoji/emoji-test.txt | Unicode 18.0.0 | `8f3735cda1f92a779d78af67cf86066bb1f07143dc22f2ac29394d9bc57ab21a` |
| LICENSE-unicode.txt | https://www.unicode.org/license.txt | Unicode License v3 | `e7a93b009565cfce55919a381437ac4db883e9da2126fa28b91d12732bc53d96` |

Emoji outside noto.json are downloaded on first use from the same noto-emoji
commit into `~/.framewave/stickers/noto/` (or `$FRAMEWAVE_HOME/stickers/noto/`).

## Bundled Noto Emoji files

| Emoji | Name | File | SHA-256 |
|---|---|---|---|
| 😀 | grinning face | `emoji_u1f600.svg` | `544b36625a90af0b952ead586044d76c00b47e112200533b9b5439c163152d66` |
| 😃 | grinning face with big eyes | `emoji_u1f603.svg` | `a27a299e4be6840946a2a6f9ae79ab059083ebc40fcd46c1056ba0d05c965196` |
| 😄 | grinning face with smiling eyes | `emoji_u1f604.svg` | `57f531a34e0c021cd6c989a2c68b15979d2a34b5bf3ae3fc0bd68b243824d5b2` |
| 😁 | beaming face with smiling eyes | `emoji_u1f601.svg` | `fb19d8afc300438b5d4921f0a306cf07122f3deab6a9d3b940a6bc8c80a9bc9a` |
| 😆 | grinning squinting face | `emoji_u1f606.svg` | `fd4fa55eeb9c57bc4358398b10ed7875249cf9301ee5f2896d1ce2e0df22c0ba` |
| 😅 | grinning face with sweat | `emoji_u1f605.svg` | `1f80f40a64d55cfdba803529f09a6baea75f921e7b274d292bff0358b13036ea` |
| 🤣 | rolling on the floor laughing | `emoji_u1f923.svg` | `57ce0a9c9552a2876cf29c14915cae56dd6ba589e7a347b3aeb3a80ef591ad84` |
| 😂 | face with tears of joy | `emoji_u1f602.svg` | `b553c8c7d447edbd684c436bdf49208ab142f3fc7004eb98fbe8ab6dc68451ab` |
| 🙂 | slightly smiling face | `emoji_u1f642.svg` | `9ebaac2c34acb2383ed164d184c046417942b42ca30a7f14eafb939aaf1fdbe1` |
| 🙃 | upside-down face | `emoji_u1f643.svg` | `5617a868aaf945d6ae23961f8878caa2e49adb28cf8855526d4aec5f608fcf4f` |
| 🫠 | melting face | `emoji_u1fae0.svg` | `3b14899455ec12ee9e57b4f9767ed1cc26f0260d86a453e0cd9ae72ae34ce5d4` |
| 😉 | winking face | `emoji_u1f609.svg` | `12f6e171841c75ee34110fd80e1c08d6bd6f29e510e0c26272cf013093bf4bbd` |
| 😊 | smiling face with smiling eyes | `emoji_u1f60a.svg` | `fdd7e8f4c8653d709319462cb5d54a6973e15042d6cf7c4c860c5c7776b7059e` |
| 😇 | smiling face with halo | `emoji_u1f607.svg` | `2c86acde97249bc72f5ccbb952b0229da93367fd97e7f03e961f1c5cf8eb0ba1` |
| 🥰 | smiling face with hearts | `emoji_u1f970.svg` | `ea04061b31c3fc1bd188b43061d4d07213863f4e1659175c4a5d2c7357bc478e` |
| 😍 | smiling face with heart-eyes | `emoji_u1f60d.svg` | `d621a55c839b758a62e2722564dab703f7ad4598466f52f62648ca70b7dfb541` |
| 🤩 | star-struck | `emoji_u1f929.svg` | `a95d2c62deb410326d977b4843e43d6c0e8d391952ae17a155d69722da1e2846` |
| 😘 | face blowing a kiss | `emoji_u1f618.svg` | `e9bd062a90885f5703e151ebd0041879b82881d46ae21fd97bac0364062587a2` |
| 😋 | face savoring food | `emoji_u1f60b.svg` | `8f95d64da4615d2c11245f96994515deee9bba8b8a14561c3cebcab1bac1f6b4` |
| 😛 | face with tongue | `emoji_u1f61b.svg` | `1bbb67aa2201116386ca441f1e2c06492a353e1fc22aea09f6bbc38d155f7c28` |
| 😜 | winking face with tongue | `emoji_u1f61c.svg` | `44523e0db4dae40b82b920d14f5d8f507402f719303e3cf88c0b3505926bf84e` |
| 🤪 | zany face | `emoji_u1f92a.svg` | `4112526c5f8deee023bdb41a361ede3017cbdb248ee590a8d7b48647b31bc74d` |
| 😝 | squinting face with tongue | `emoji_u1f61d.svg` | `34f87412599eabaca8e877c58fcf70583ef3fb48921089b62a8ae9475b840e91` |
| 🤑 | money-mouth face | `emoji_u1f911.svg` | `a37ec43bf3ed27a5075bb1f5d4989aa0ec274c5f86a296ff7d6411033cbfabb4` |
| 🤗 | smiling face with open hands | `emoji_u1f917.svg` | `112355c0ab7dd1b03e64f5ce6229a845082f7b3a46adb6cbdd9544be68234af6` |
| 🤭 | face with hand over mouth | `emoji_u1f92d.svg` | `f972ed9ef6375882ba01aa34ab6424632c216f2420efa33dbe59af1dfdaa08d7` |
| 🤫 | shushing face | `emoji_u1f92b.svg` | `94ba3b190ab0f7b50dfd35776e7bb9bdd3d0c93c512889e648b5344299058dfc` |
| 🤔 | thinking face | `emoji_u1f914.svg` | `b393f008e46a8813060545984a801d2304573860aaedb828da3ea20520d83a68` |
| 🫡 | saluting face | `emoji_u1fae1.svg` | `08df18a21142870fdfd685b6bc9beee7d0c23fb55a698cd3f2ee722414e9bb36` |
| 🤐 | zipper-mouth face | `emoji_u1f910.svg` | `90b28dfe7d0f164ac6a6d6102c6c887c3735d8b6fd7843e24fbc5b6d5fd0be69` |
| 🤨 | face with raised eyebrow | `emoji_u1f928.svg` | `9decabdd87af390d9a97f98a429ce007eefd5f5786aff1779210a2d3f3ca12a5` |
| 😐 | neutral face | `emoji_u1f610.svg` | `0d6f6357cd40e831116083376c4d1236fe781e59231d87ccd66cec79839aa212` |
| 😑 | expressionless face | `emoji_u1f611.svg` | `dc2636e6eeb944460fd0a6ea51d3e32e3cb04ad7e525be59cc216488e1dadd24` |
| 😶 | face without mouth | `emoji_u1f636.svg` | `d65ac81236d1fd8124c68525b84df9736132196613ab0b950bcf6eef4fdda6bd` |
| 🙄 | face with rolling eyes | `emoji_u1f644.svg` | `dcb421412a6b94a0db189ca1a6bec6397167e67cfee5fbec38c566eaac31f0e5` |
| 😏 | smirking face | `emoji_u1f60f.svg` | `068460414193d024f90c52bda092ce301e36caeb29c6406231fdd3e9f83f2109` |
| 😒 | unamused face | `emoji_u1f612.svg` | `53efda47803eb7591daf3012555d6a8a249375790a36caeeff5a5675458f9b59` |
| 😬 | grimacing face | `emoji_u1f62c.svg` | `abd20a005f87335bdbef10ac65a9b7604fb76c88f3a501fbbd0ba0df5aadb43c` |
| 🤥 | lying face | `emoji_u1f925.svg` | `01b5933e2520404f8011bf26d80c5460808b13ed43d663af63aa1b404987827d` |
| 🫨 | shaking face | `emoji_u1fae8.svg` | `a17e39f3d64bb3842a893ef1b5ebffc4078c676b18295d8035454e48852964cf` |
| 😌 | relieved face | `emoji_u1f60c.svg` | `635d51fd28352143f29e6d1de15d93600de4acdf799f3579eadfd97f5d3a7484` |
| 😔 | pensive face | `emoji_u1f614.svg` | `4bc7c6dba2e1c0fcfd157dd43a1cb981827b351c6829be9db1086a06d4b5023c` |
| 😪 | sleepy face | `emoji_u1f62a.svg` | `4f7063edd1ef5f2a6e411dcde73ef2b2acf35536fc9be5d40f14261cbd314650` |
| 🤤 | drooling face | `emoji_u1f924.svg` | `52e1b4c60c7ee00e081df8151fa5036a42cf7e34f360520b2f9194c1cc8b70ca` |
| 😴 | sleeping face | `emoji_u1f634.svg` | `d3934f23e44d0c3d404ca53dce557dcf1d5f34f4ea013df79c82eb691162b27f` |
| 😷 | face with medical mask | `emoji_u1f637.svg` | `99d2b652e5ebba4badcec39d4c6d88e23889852ca12839adb3519c742a72caa5` |
| 🤢 | nauseated face | `emoji_u1f922.svg` | `6a1197b82740b13d1774716951bfc0f808494d52ce1e4e5bc6da4c0b966c3e58` |
| 🤮 | face vomiting | `emoji_u1f92e.svg` | `64e3b2beaa72d539768f0a3d1c8af2fb8ac83966f836f20eef9c1d290cd72f95` |
| 🥵 | hot face | `emoji_u1f975.svg` | `f8a804e753e9f084f8ce31f034f3dbabd901a57948075f8c6b197aa88faba436` |
| 🥶 | cold face | `emoji_u1f976.svg` | `d394764ef93dc526361b3467b4debcbac40302efc0af00071b62bf8ca2454744` |
| 🥴 | woozy face | `emoji_u1f974.svg` | `c072487bb162878c0d5b7c4ddcbd4823a7c9d24e02254e5b1208e3cd8ec8a5de` |
| 😵‍💫 | face with spiral eyes | `emoji_u1f635_200d_1f4ab.svg` | `381c954b54bf1dbc46e11b6fed20ba7861e0367fc22f369657c62eb3eabb7c51` |
| 🤯 | exploding head | `emoji_u1f92f.svg` | `9756b17ba39d4af1efe566ced02b182bbe99a37d049d5e9bb68bbbd383b426dd` |
| 🤠 | cowboy hat face | `emoji_u1f920.svg` | `ca656e4cd8f32670a30b8f84e1e17f35dc242f349bcad966633b3932311d81f9` |
| 🥳 | partying face | `emoji_u1f973.svg` | `4da128d998c66e5f14761c92fd9c61264fdcc0c6840edaf3436fdbd8aa47f5a2` |
| 🥸 | disguised face | `emoji_u1f978.svg` | `e5da8952c54e203ef02ff9a5f397599d3917dd56fdacb68eb49d51a385b8a835` |
| 😎 | smiling face with sunglasses | `emoji_u1f60e.svg` | `98f1d7f1406ee3ab299a93586be1de0b0987bcbf946fabed082d96699e27e2a8` |
| 🤓 | nerd face | `emoji_u1f913.svg` | `ad73b5b7855818bf6a1a06f8019ac288c82c1471caefa4b7c7f3a643448e131f` |
| 🧐 | face with monocle | `emoji_u1f9d0.svg` | `24e3abf6e048280e5fb94003c99e1b673e67423e5cd23b1901bc16e1d84e71ff` |
| 😕 | confused face | `emoji_u1f615.svg` | `1baf2f60426e8c7f8985cec4fe0fbd958d1be3b9965864ab974f84f5239f4f97` |
| 😟 | worried face | `emoji_u1f61f.svg` | `fb7a6d16ad134de28deef446386bb93907a1eb5fb9507f9fe84fc1e8c7c7a472` |
| 🙁 | slightly frowning face | `emoji_u1f641.svg` | `d0ed18994072e6caa1025429278322c0546f5d2560f63851a551f08cd133a3da` |
| 😮 | face with open mouth | `emoji_u1f62e.svg` | `54ad6d9c2af5d4d3e7e32523333b97cfab0bcb93239c0d4446d15dba5bc000d0` |
| 😲 | astonished face | `emoji_u1f632.svg` | `4bd2d555a2e8cce59be099d9dc2061f6c418142bb527f9163f1f00521be9b1c6` |
| 😳 | flushed face | `emoji_u1f633.svg` | `79f451edd62fddf9c0490b72c5ef738cfe9420410f745e0a7689bcaf94c5549f` |
| 🥺 | pleading face | `emoji_u1f97a.svg` | `7ee641669ff26130c22eac8b9dc63638ce884531ffbe9af317d2b974f40f123d` |
| 🥹 | face holding back tears | `emoji_u1f979.svg` | `60efb0d44b9026a682d14b37414eaf4f86b4ad99c23e93d93d9f4d7b7baeae45` |
| 😰 | anxious face with sweat | `emoji_u1f630.svg` | `17a4b2a91819a6addd935591ab07f090dd4edbce5c022028160acc6e882e127d` |
| 😢 | crying face | `emoji_u1f622.svg` | `1fc143ad6d49c38e23db196ce4fa99d83f3bc93fbebd8de3164d56eba325f530` |
| 😭 | loudly crying face | `emoji_u1f62d.svg` | `b8b0845817217b19602544b7f5d0a681fd29f5d15564540de442c49e963f57c7` |
| 😱 | face screaming in fear | `emoji_u1f631.svg` | `0cdebcbcba7edbc42abf9796db6a9968ca15e2a92b7ae1fa39622d07800a619d` |
| 😞 | disappointed face | `emoji_u1f61e.svg` | `013f523dc0de817c4a7aff5abd5552a9a9490b1d53e4d398267f0b2cde90fd84` |
| 😩 | weary face | `emoji_u1f629.svg` | `82cf1ea480e759b4bb8beb57e1282219d01d129005d531b3744500a7e48bbc55` |
| 😫 | tired face | `emoji_u1f62b.svg` | `ce8cfc544577406cb2fc4caa73240995d3a34c4bdd17f51cdbca9f476e035f79` |
| 🥱 | yawning face | `emoji_u1f971.svg` | `75e294cf3be90446171eec0823158545c07b36532fb56adc116adbf5d219ab7f` |
| 😤 | face with steam from nose | `emoji_u1f624.svg` | `a311a2da5b0b8befc30799fadd470370a18082959551958ba27031c5496c82f7` |
| 😡 | enraged face | `emoji_u1f621.svg` | `1646eb245c45d4159fade1bf05d43246f632dc6976f8ce0ddedf11f7b2cc97e9` |
| 😠 | angry face | `emoji_u1f620.svg` | `31efac37a51fa060330f5b03bdaaf0a875b1270aa355dcee4a6760fa5b8860cd` |
| 🤬 | face with symbols on mouth | `emoji_u1f92c.svg` | `9742a1c19b00db672db85bd7b50a4239655b0f33ecbb58c502f488c09e03988b` |
| 😈 | smiling face with horns | `emoji_u1f608.svg` | `f87c7f779393ed43dcf73543c994d97d941c1ba3ce22cebd642983e9e00ef5ed` |
| 💀 | skull | `emoji_u1f480.svg` | `ad67a7edfb36d64d164231e7bb3a6c8a6a4b3596d2a0a7ab637b87a82fa40799` |
| 💩 | pile of poo | `emoji_u1f4a9.svg` | `955782f8c199072ee768a7f9dc81310be936c742e32003e2e04ff51047ced477` |
| 🤡 | clown face | `emoji_u1f921.svg` | `1cae785dddb0d1b76fce7995af359e91fbce0bd72f96b7f9571ab3b9aad60e9c` |
| 👻 | ghost | `emoji_u1f47b.svg` | `d140d54915aaf62ab02addf938fe291390b75b25087206eb15d42e948999aa25` |
| 👽 | alien | `emoji_u1f47d.svg` | `8e0dfa8faacb490b186fcf6915fc7ed7b4a90c48420bac61ce1979477d58aadd` |
| 🤖 | robot | `emoji_u1f916.svg` | `054b7dd712d5585015afdd678f4f3b7bb41a73cc6c20b572a50344693420f532` |
| 🙈 | see-no-evil monkey | `emoji_u1f648.svg` | `e50c83a98b08bdf73d27101280164b99e14ea97205a72e1ac5c266d71685a694` |
| 🙉 | hear-no-evil monkey | `emoji_u1f649.svg` | `6999075a67069d09d141214c6d638b7f7efd0096b9ef67c4ceea3c9d0470130a` |
| 🙊 | speak-no-evil monkey | `emoji_u1f64a.svg` | `de7c15c3c6e768e0fecd0167b121dcd7ab286320430dc89c126b76d3448c8548` |
| ❤️ | red heart | `emoji_u2764.svg` | `280a633e0e72c7f45a0bdbc819d55d3de71dc47439d3024a0b9d3d7c76642023` |
| 🧡 | orange heart | `emoji_u1f9e1.svg` | `62edfcff43f56d47796e30d843715875cb01a203045d326dc502f99f34ee7484` |
| 💛 | yellow heart | `emoji_u1f49b.svg` | `9bfeb8f80bc9416353161b5c6a6a6ec91527d6e5de75ed44c344aed9691d3cb5` |
| 💚 | green heart | `emoji_u1f49a.svg` | `e6cb7b94cb60c83adbcb4c6103a0d88fe31742c76f37944149a7fb8f9e469ec5` |
| 💙 | blue heart | `emoji_u1f499.svg` | `d0d465cfd03a50c40dbd48db6f31f8ab2ce7822f236ffc262ad60c96de744081` |
| 🩵 | light blue heart | `emoji_u1fa75.svg` | `9ddb7ecd9788c1f3b050b6806e8d8ef292b5c200401c5845f10ea45fbfebc6c5` |
| 💜 | purple heart | `emoji_u1f49c.svg` | `50af2dffeb8c1805d6a735c11ab3918cedde60cd047c06d11c2a3eae80dfc543` |
| 🤎 | brown heart | `emoji_u1f90e.svg` | `fa907ae4ef2fa351ea437badcfb3b58f4d16e88852f1409d573e2941c2c8bd05` |
| 🖤 | black heart | `emoji_u1f5a4.svg` | `b0767f5fcd517bed57f951b186125b5161f3d84d745d4fedeecc740597a5abe8` |
| 🩶 | grey heart | `emoji_u1fa76.svg` | `daaf8f451e0f0c885114700549a3fe0571842b1211ee02ba7f37533b616dd1a6` |
| 🤍 | white heart | `emoji_u1f90d.svg` | `63d02aa34cb7d8f1b4a9ef4a7f9bba4157399361c866d3bd80c75a7dba2d4c0f` |
| 🩷 | pink heart | `emoji_u1fa77.svg` | `9299d51482f0908aac34a8ce31742cc3af1878f6b82f3bde67ec24ed04137994` |
| 💔 | broken heart | `emoji_u1f494.svg` | `149d46a3730ed67cdb00fb9b88ec3005a6dec041ff9df3af37c9c7d30e4f7a0d` |
| ❤️‍🔥 | heart on fire | `emoji_u2764_200d_1f525.svg` | `cb56cd897c225b28d01553e326d1907ca35d46f64003907551044b62cd0fc28c` |
| ❤️‍🩹 | mending heart | `emoji_u2764_200d_1fa79.svg` | `8686cc4b21aa810a00924a80dfa81f879bbb35db617ad8aecbab6928d6f137ec` |
| ❣️ | heart exclamation | `emoji_u2763.svg` | `d6a0d3569a9e74f1b3dda726850c374db10a66b76cf49c1a1c6b07a47061a71f` |
| 💕 | two hearts | `emoji_u1f495.svg` | `f180286bcb4ce5cba8cb7c1981aa80d472befdb100886e8c44843c83f6c746de` |
| 💞 | revolving hearts | `emoji_u1f49e.svg` | `c5a43bc5d12bae090cda552502424786b0cc61e21b1a1019dc3a33ba36f3b635` |
| 💓 | beating heart | `emoji_u1f493.svg` | `5f42a64be4bec45cd3a6d7a13e2ec58954b559c0373f8c0c88b9e80c24efba03` |
| 💗 | growing heart | `emoji_u1f497.svg` | `880f8ac6f71a0e81416ba17526ea5010d649cb70ed15a0849d0380f59369dbc3` |
| 💖 | sparkling heart | `emoji_u1f496.svg` | `80836154629d0a447612d308ad600343100dbcda03779a1ce71aec36e40d69cc` |
| 💘 | heart with arrow | `emoji_u1f498.svg` | `eb5238e646ecba33b169944f60a7af5a38fffe789efd9ef1891fde61d965a70b` |
| 💝 | heart with ribbon | `emoji_u1f49d.svg` | `b58f2df72791bd8de83a7aa6b2a368d7642880bb37b6ea80e167f6bc2db5a365` |
| 💌 | love letter | `emoji_u1f48c.svg` | `166acacbe38c229aa9d1cdd6abe8acdd5c52ed53dca4d6f3d8a77ba79378315d` |
| 💋 | kiss mark | `emoji_u1f48b.svg` | `8cf6849dea2e1625b65d87ac63760049e53fb82579bb7de83729ca58d3f739fc` |
| 💯 | hundred points | `emoji_u1f4af.svg` | `929d452a207acc4cb53f18fe4695a4a3620d665a32f1f8123e5064be3de50581` |
| 💢 | anger symbol | `emoji_u1f4a2.svg` | `a7f057b8bb42b28d5990a57c31b269634c1a2a138d1320c36778172353d7c111` |
| 💥 | collision | `emoji_u1f4a5.svg` | `485f4c7cb8810c76479f78aa577a07bcd8e2a84ddc3edb9f1abcb86c515a86eb` |
| 💫 | dizzy | `emoji_u1f4ab.svg` | `c1f614c57f6cea9b9afc33e81e1bca86b8526b81c70d5814eff282966e91d219` |
| 💦 | sweat droplets | `emoji_u1f4a6.svg` | `9cb646d47982c91dfad54a71e6be69f55b59422ad4e7742824a2f34fde238ecb` |
| 💨 | dashing away | `emoji_u1f4a8.svg` | `98ee6ee9fad09e1f60bb9868b9a2714c1c7ddd8008507e2838d45e20d2d03fa5` |
| 💬 | speech balloon | `emoji_u1f4ac.svg` | `d2d2e6ae39b25dfafd8abce29c96f0fb90beafa2cabde9e8d8ac10db96d80ff1` |
| 💭 | thought balloon | `emoji_u1f4ad.svg` | `bc0f768cf6fb49ac55c4150936bc9994294f8e8f7456265bbd0d43d5b78b9f16` |
| 🗯️ | right anger bubble | `emoji_u1f5ef.svg` | `33a7a39758525ce1a0a3d17587f101b605cf1e95c565df1f4a21a479bafa4d3b` |
| 💤 | zzz | `emoji_u1f4a4.svg` | `46d5b0081937b7a97b2e658ff0ed32fb8a678b577b54d9af849858bb6279e0a0` |
| 👀 | eyes | `emoji_u1f440.svg` | `16f27c96190d66fdb56a7e5250b795a96bdd30b95b91a88e7d36c8387b166249` |
| 🧠 | brain | `emoji_u1f9e0.svg` | `77a7f330447c590c0b16d6b78553bb58e8d04d08570af77fbbd43c31d0fc54df` |
| ✨ | sparkles | `emoji_u2728.svg` | `e17f4ea67fb41fd082235eae90f03722980342d478c817e1359ec068d2fa64ab` |
| 🔥 | fire | `emoji_u1f525.svg` | `dbea451b6cba787df0bb9bc84ceec1bed96e499e8b876b80682ce323f83b1a1b` |
| ✅ | check mark button | `emoji_u2705.svg` | `10d5be93c52a1fc0bcd195dee9485445daeb9f2398f9f58e513e3c27f95a52d0` |
| ✔️ | check mark | `emoji_u2714.svg` | `97136afe385ffd572569f00f22c4e0ea0fc2f4bd8c781567d36202c0ea5cc9a8` |
| ❌ | cross mark | `emoji_u274c.svg` | `0ccbebbd79d7244d142eff2838125e21c8100d51bbb29a0ad17ee7ca7fdc0c3c` |
| ❎ | cross mark button | `emoji_u274e.svg` | `620bb1f5d854b2826f35ec6b0c0849bf5beeb2a463bd31b1bf33188ec76e90fb` |
| ⚠️ | warning | `emoji_u26a0.svg` | `040e0a04356c12994f61a7011f47c7f278394f039feb01b5f3b2f82be3c7cc1f` |
| ❗ | red exclamation mark | `emoji_u2757.svg` | `556318965275e31a0c299bd74f4f2b9122e0e8418491bbf35c319307a8198ea7` |
| ❓ | red question mark | `emoji_u2753.svg` | `9f7eb17e382785afb4c1a6696a2c77b06c46910e104efe120c595bb1b6e842e9` |
| ‼️ | double exclamation mark | `emoji_u203c.svg` | `37761b008d143e5663dd0486985e9392258292c3c2410b3b85385a4b89c91901` |
| ⁉️ | exclamation question mark | `emoji_u2049.svg` | `e33b3ec9c545be108cd15aa09ba11e2c937a5b59009e8d5a43a928e5562298b9` |
| 🚫 | prohibited | `emoji_u1f6ab.svg` | `2d20f9f96ce7eed0ccc3287fb38a9d14f8dc843b4201a0109ef23d28f0298b8f` |
| ⛔ | no entry | `emoji_u26d4.svg` | `19b6d3731e68c06dd2a82fb87db156a99e3feea673b8d0f724c24903298089cd` |
| 🛑 | stop sign | `emoji_u1f6d1.svg` | `bafaadf1cba31516427c1e1ed96ec24801ca0d5d4c2ae37cd1d059504fe5d60b` |
| ➕ | plus | `emoji_u2795.svg` | `2045906483666dd3570e9cf2e37ada7f6904f179e8b9eeb34b9ea824539aef7e` |
| ➖ | minus | `emoji_u2796.svg` | `2b78e115ad1beacefeb29fbcd7e5a0ccb0869b1f0d9d20e60100b312498dbbdb` |
| ✖️ | multiply | `emoji_u2716.svg` | `5ad9f150ba32ea04630f7dad1e8d5bba201b1cb561072a678c6eec639e07e49f` |
| 💲 | heavy dollar sign | `emoji_u1f4b2.svg` | `60ebf3c876a96ba4633578b2b7203fffe77693df0191f9806d56ba90b2dea58f` |
| 🔴 | red circle | `emoji_u1f534.svg` | `6494a366d3d61b9dc364ce1470b7a0bfc6bfd3ec31b763c769a99f3bda8cbf68` |
| 🟢 | green circle | `emoji_u1f7e2.svg` | `c2908c90892eb4490f52f07e8b2697bc7c14b153119d24b494c6ef7ed9241c17` |
| 🔵 | blue circle | `emoji_u1f535.svg` | `0357b9dca98a1fc5b7bb62e08824a59ea5c70fd4f6eddff3442a35c6eb1b2c44` |
| 🆕 | NEW button | `emoji_u1f195.svg` | `10ae1fa782677af923dcc1ddf5aa814c6fd63e1714dd648635d62d03e26b7ddd` |
| 🆓 | FREE button | `emoji_u1f193.svg` | `ac380aa63d23ac945e80ea85e4066b7ae2b0c678d86a950c704cecea32e70b0c` |
| 🆒 | COOL button | `emoji_u1f192.svg` | `6b572f966a93a22c023b3da9348463e025a3cd077f32f584e70b67e96dbbe48e` |
| 🆙 | UP! button | `emoji_u1f199.svg` | `c05f78330640b7980350e0bb9a69210db46326f7a05ede24291525e93dae7e42` |
| 🆘 | SOS button | `emoji_u1f198.svg` | `53b229776f24f606e7a25b2e4236db6e2fd10185f84340ac47bdae50ae48464b` |
| 🆗 | OK button | `emoji_u1f197.svg` | `04eca5039d907800a586fbc3d271dc411fd367a64f35719098ce3c2a65f077b2` |
| 🆚 | VS button | `emoji_u1f19a.svg` | `3f3608d6c34ea3d7b3cbb076d930f0da3bdaafcc22ec6a9cdae616924fe202e5` |
| 🔝 | TOP arrow | `emoji_u1f51d.svg` | `4555f06fbec985dff8feb4aefd73c444720d925e53d6e9d4e7f608311842ea94` |
| 🔜 | SOON arrow | `emoji_u1f51c.svg` | `4f384c323b06e93b08070df0ac185804df2bc6fb6a113cb306e523426fce0d7e` |
| ♻️ | recycling symbol | `emoji_u267b.svg` | `adc2dd4d08bf27fd9739750437bf9c2cfd730e7051f39444dde85134efe0e7b7` |
| ⬆️ | up arrow | `emoji_u2b06.svg` | `bea3b5f761d0156247557f339ac21d47ac5d1cd2a58e7b8a90175f460661d18c` |
| ⬇️ | down arrow | `emoji_u2b07.svg` | `7f4b497b9509186806fe19d9d060e0385af69a6cb47d192f9484a5b804935b62` |
| ➡️ | right arrow | `emoji_u27a1.svg` | `e69f9b926ce119b754ebc2a175d7c2326aa1097f7cf8abf3477f56dcf64abfb7` |
| ⬅️ | left arrow | `emoji_u2b05.svg` | `c0f190bbd821ff47033eb0f64613a381493a319dd9224299ca874a28a7f28eeb` |
| ↗️ | up-right arrow | `emoji_u2197.svg` | `cf6037ad73375ef3a3d423a669cec4ba85a094eb1dd855f89b391d1601c8b39a` |
| ↘️ | down-right arrow | `emoji_u2198.svg` | `9546a03719b98e9dea4005151638d7cb8dec7b02693e510a807066abcd0e117b` |
| ↙️ | down-left arrow | `emoji_u2199.svg` | `1ef46fb888d9717d6f2b78e5f70a1b94e4bc256e808ca777511295050dccfeda` |
| ↖️ | up-left arrow | `emoji_u2196.svg` | `42b3cb4cbdafe82638dbb43b8e31afa5382cf9e5f7ee98bd21c9bc42c6758538` |
| ↔️ | left-right arrow | `emoji_u2194.svg` | `cc5e2af30698f1f4febbd2db3ab7cfd51fa5342fec1dab4a313c765ad27f29f2` |
| ↕️ | up-down arrow | `emoji_u2195.svg` | `cc5d5591d9b2a09446b8f13da72aa52fc6df25ee76cf68852706a3efbad381b9` |
| ⤴️ | right arrow curving up | `emoji_u2934.svg` | `b6ffdf2d8e036c81e8dce15822a36fefe776aa144a32e667a3865999b716c19e` |
| ⤵️ | right arrow curving down | `emoji_u2935.svg` | `d166a93733cd3ab1a7b568ca29914920fa534e821c2a96c8a4a94a6f0a97289e` |
| 🔄 | counterclockwise arrows button | `emoji_u1f504.svg` | `c747eceb6ca20e3fd4bd305da3f306fdded6bb03f0fb452334cb705f1e3fcfa9` |
| ▶️ | play button | `emoji_u25b6.svg` | `760cbc04866617f8e8c885675573c6f12c183de7350b9daef349f3aeca69b7e5` |
| ◀️ | reverse button | `emoji_u25c0.svg` | `2c5657714f9d73494b8b20e03a1caa4a785f95a084fa2086db6fb83f3d5d0466` |
| ⏸️ | pause button | `emoji_u23f8.svg` | `bf23dc5faaca53a02f9eff1dfea905c91265834ebbb6fe8f6ce16487a07c1aa5` |
| ⏹️ | stop button | `emoji_u23f9.svg` | `a16119642762099b5349e71c1b912ccee2b8813f99ecb93847704d11d21b5858` |
| ⏺️ | record button | `emoji_u23fa.svg` | `6683b3e16c3d68f911ae7bb3415163539b40d2a56ea96caae833970aa0893fe9` |
| ⏩ | fast-forward button | `emoji_u23e9.svg` | `5752e0c0751cee1ad457f2b8558f57d61fdd3992efc10f2c88b6c7616f37777e` |
| ⏭️ | next track button | `emoji_u23ed.svg` | `2045a9b5e5358e93519931ba128eb4e53e71b98829308cb17552ac5b2ff65a75` |
| 🔁 | repeat button | `emoji_u1f501.svg` | `38aaa6a8d030b3b3fde8b761125b01323e52c730d74e6748de59cd8f33b8f44a` |
| 🔀 | shuffle tracks button | `emoji_u1f500.svg` | `d44406188dd85cd064494d9a31f2f6009954e0ec91690c281f91c34aae758f76` |
| 👍 | thumbs up | `emoji_u1f44d.svg` | `c30d8e01a118cb2dce565d9153cb885111fade63c8191770cce4ced236dfb98a` |
| 👎 | thumbs down | `emoji_u1f44e.svg` | `06a70158ec233b780ba54bffd2d56d555288fbf9eb055e5c7a20e00967655213` |
| 👏 | clapping hands | `emoji_u1f44f.svg` | `34265e9431a758f6c4d3e88365b35a3e338cee0b1d84cfe9682a5779e52f452f` |
| 🙌 | raising hands | `emoji_u1f64c.svg` | `ec89c9a4ea2a348886d2ea4a4711d79526f792acb06ee71da6a590438ca1c897` |
| 🙏 | folded hands | `emoji_u1f64f.svg` | `3eb0ad703c9051666db5c387d292abec4f8319a5c774945745846c5163a7db5d` |
| 👋 | waving hand | `emoji_u1f44b.svg` | `5ffa4704bf0bb9a5724f67c647f793bb584e075c19177c21e1aefa8fd65bf016` |
| 👌 | OK hand | `emoji_u1f44c.svg` | `affb072fa77f011abbd228fe264c97d164ad8a94671507a79d447d252ab699c1` |
| ✌️ | victory hand | `emoji_u270c.svg` | `3754df0f62d32bb39963e37a30616547b25380e653107e708bd498a92c6ce46a` |
| 🤞 | crossed fingers | `emoji_u1f91e.svg` | `a0c6ad4619f8d9682bff0cb6b7a63c727599d33138b47e5d63cfa8f614a911d0` |
| 🤟 | love-you gesture | `emoji_u1f91f.svg` | `a95cef9bb153f5a50d22d630f8b019bf0a0715599c0891281451d6384e662137` |
| 🤘 | sign of the horns | `emoji_u1f918.svg` | `38c5301d1af4e68a3e90dcb5031548dbd06bb0f7902da72a14f45a0a983ede14` |
| 🤙 | call me hand | `emoji_u1f919.svg` | `ef0480668a00c405e246677bc12683b24920eecafc52fcd9af35dcc3cf7bbbfc` |
| 👈 | backhand index pointing left | `emoji_u1f448.svg` | `a079cc1227c7dd48b71a98fba7a1e035a44f5cd7aa1f54ec98d787249f882a2f` |
| 👉 | backhand index pointing right | `emoji_u1f449.svg` | `7762371097ffd0c3b416360f03983a50e7d1fbf7c68e7a9088f5d3cb5320384a` |
| 👆 | backhand index pointing up | `emoji_u1f446.svg` | `24f848ace5e4ab50704d2d17a0fbaf4f8314d094e103f3e58f9effe5f1f3719c` |
| 👇 | backhand index pointing down | `emoji_u1f447.svg` | `d319809bdea5824e7e3d46b0ed1305818821a72588ec9f6985e581554ea07eb6` |
| ☝️ | index pointing up | `emoji_u261d.svg` | `0b8fe96e0a375af217d52a127cfedf78ea05cb08ba40d1ad35e20ecd3ffbe20a` |
| 🫵 | index pointing at the viewer | `emoji_u1faf5.svg` | `8e21e1b2ebdd2110253a814e2e79574e146c2dc127049ba3acd65a1da4b10336` |
| ✊ | raised fist | `emoji_u270a.svg` | `5d4e29b3c20963f39add4659c60a240bdca99f88ec01f81376a92cf2325cf19e` |
| 👊 | oncoming fist | `emoji_u1f44a.svg` | `5b8a6be4ec0edc112c334e9e3903e125cb0c134aa1b7ada0f501a45108b7c245` |
| ✋ | raised hand | `emoji_u270b.svg` | `301904282d7ba800a4ee9863dad658f2c4c6b2c3b5326df9f2db38666824d02c` |
| 🖐️ | hand with fingers splayed | `emoji_u1f590.svg` | `265ea9f0837353366f5adb0ddf49ec432fde1eee99bf1afb1dcd6ca3fb403063` |
| 💪 | flexed biceps | `emoji_u1f4aa.svg` | `7dc3422399832437476f9ba9e0badbf63a8bf955694b5a568770ce95c97b7a25` |
| ✍️ | writing hand | `emoji_u270d.svg` | `e7ffaaac174465b265466766e78e5019937120d5a3cfce5f17fffbfb4d071922` |
| 👐 | open hands | `emoji_u1f450.svg` | `4eff49ea08f7b7aac75059309175079b5c63ec4fbec075b8de335df7cf00bdec` |
| 🤲 | palms up together | `emoji_u1f932.svg` | `1c90df5f699e80ab61009a4c1e44e9473e46c2eae35a5cb5f472795475209631` |
| 🤝 | handshake | `emoji_u1f91d.svg` | `f20707b7dcb0704be9b456d526aacb42c10acbb72e61fd8a69e2a64734029321` |
| 🤌 | pinched fingers | `emoji_u1f90c.svg` | `e3f7a001ee9571db337cd82637d51c2c16ad9aa66f50ebbc4884e12f5b391e65` |
| 🫶 | heart hands | `emoji_u1faf6.svg` | `a4296676c46f1f7268d9d13c8faa9cffd5eacf18c118a97ed7a8f02da1483217` |
| 🤦 | person facepalming | `emoji_u1f926.svg` | `55438171003c49f0e4c9055aeb6c5caf5113fdb0df3affb4aa207690d2166497` |
| 🤷 | person shrugging | `emoji_u1f937.svg` | `35821c6ca2151d6ba10e4a81a5e9b5500e20651b1fd8fa2fca1a1bc85d53158e` |
| 👨‍💻 | man technologist | `emoji_u1f468_200d_1f4bb.svg` | `8210251b8823ecb7638c2ffb9b3a03535329c9ff71583a5c2dd9ab297a578711` |
| 👩‍💻 | woman technologist | `emoji_u1f469_200d_1f4bb.svg` | `0272b4c3282b65dc2b1eba543b37b6b12ab7bb2629bdb40c24a3e2fd2d5a2795` |
| 🕺 | man dancing | `emoji_u1f57a.svg` | `5b5f861d91150f3b5b30d4c73e06a13faf0c70944ea56a4da6322a0c5675f6cf` |
| 💃 | woman dancing | `emoji_u1f483.svg` | `5287efe16716cb6b0edf2cfabdee04c08e663837e904fee0bb0cc5c3484a4c36` |
| 🏃 | person running | `emoji_u1f3c3.svg` | `628c8c6648a958c34c50defe523f643624308bfb34f5773bb856a8984e30537b` |
| 🥷 | ninja | `emoji_u1f977.svg` | `8f8abb7a82db101e93b67d5374a2be6ed67df2f6a152278bf23145579470ffb3` |
| 🎉 | party popper | `emoji_u1f389.svg` | `4ab7ad6e03994f59b270eca28efc08e408d74a868aa025bb4d4576c195d1e522` |
| 🎊 | confetti ball | `emoji_u1f38a.svg` | `195e8e20f86d4b98855913f1f4ce81dcf1e8828432ca4c2cdf3d29673e14623e` |
| 🎈 | balloon | `emoji_u1f388.svg` | `1557f246f5714cdae0ef14fc9a1fa04a12800577a64e7867163d6526ecc4ce1f` |
| 🎁 | wrapped gift | `emoji_u1f381.svg` | `f8df9f99dd7e8582de860c15f037a141f1b7f4c531e5f80f1624d5aa472ba38b` |
| 🎂 | birthday cake | `emoji_u1f382.svg` | `ca3bb5107ce0bf930ce438d30afa4d204d8b11327235c24257f2d8150b5e0254` |
| 🏆 | trophy | `emoji_u1f3c6.svg` | `58ee1c738abfdd3559d68b953a6675a1c9d9296cde6d5248d90872d413209faf` |
| 🏅 | sports medal | `emoji_u1f3c5.svg` | `3952a5ea94390a0170cfaa768739a2759f4499ae90a948e4934a2b752289ab2b` |
| 🥇 | 1st place medal | `emoji_u1f947.svg` | `8d73fd7bb886ea84d81fb14bdbd674fb080d8e3e3259896c1582f241dc25a1f5` |
| 🥈 | 2nd place medal | `emoji_u1f948.svg` | `1f934e60df90b6152df76e1528cb7a6f4ba7957d2f873f42b7fb13f28d6a409d` |
| 🥉 | 3rd place medal | `emoji_u1f949.svg` | `655a7d163b236c3e26606d179c92f782adefc1519dab84c5a83d10ff1f782b6a` |
| 👑 | crown | `emoji_u1f451.svg` | `c517f4ae5d37c19f34be15e84ce6204b121b27f0d5309cb8eadaeb1650820ae4` |
| 💎 | gem stone | `emoji_u1f48e.svg` | `ba6ab8c4d6b046e24e3a898f0372d4e69225f60cf25e818e60b8efb653f2b57c` |
| 💰 | money bag | `emoji_u1f4b0.svg` | `75b9bbdcac486261435af6d77b599e43265c8dcd017be9bfb704c9e12a2d41f2` |
| 💸 | money with wings | `emoji_u1f4b8.svg` | `7a5fcb65a41ae9248fe592890e24bab61a61eeb5f9e966fe421ef1d84e475cb7` |
| 💵 | dollar banknote | `emoji_u1f4b5.svg` | `10862742894a70b2b5684bfb483a79666a45b524a8124861c3987e0d10d32291` |
| 🪙 | coin | `emoji_u1fa99.svg` | `568f839e5b78fe14c09fce74eca1f6c024cee39c72afe20a80f0f5fec39d8ba7` |
| 💳 | credit card | `emoji_u1f4b3.svg` | `87d31086ceabdb60fe21ad0f8c85d7f49bb02a3e74e17950b7b01151b91d22d6` |
| 📈 | chart increasing | `emoji_u1f4c8.svg` | `8db1bf08b9b98f025b6be0e0cefe7f650753aab7800965e51fd02f3f429e6844` |
| 📉 | chart decreasing | `emoji_u1f4c9.svg` | `979e90a4d5072c7351f7060d67968c207adbc3788b0fc3ae3956cc90946b37a0` |
| 📊 | bar chart | `emoji_u1f4ca.svg` | `d8d539afef021684f2ec56b0ddd40c1a363c699ed883fac9179b05858f312e4d` |
| 🎯 | bullseye | `emoji_u1f3af.svg` | `1c57c13919572c9cc81d666d78e02d1298dbda8bcb82a1cbdfba41f436b3a455` |
| 💡 | light bulb | `emoji_u1f4a1.svg` | `4c3d9c210c03271ebe63b9f86ab3e9a33d36483ed5920e116d7efed6c095def7` |
| 📍 | round pushpin | `emoji_u1f4cd.svg` | `c410eebb03aa1ac88d10563ca204f118e79303f6d4c7294945e1165766679fbf` |
| 📌 | pushpin | `emoji_u1f4cc.svg` | `833bd37ad8f3ae8e4bd6857309b104f13d78b9be428ff7018a75836d8793f7df` |
| 🔔 | bell | `emoji_u1f514.svg` | `6594e3db7bd9ce3a9a5a3e98a43eef75456da9ddd926994b39947285006c0d88` |
| 🔕 | bell with slash | `emoji_u1f515.svg` | `7f6f513626ff8c2688858709eb7ddf9792e4bf8aea3ef3ae8e7870aa7aded643` |
| 🎵 | musical note | `emoji_u1f3b5.svg` | `62fbf0b5800653d86fc36a473abd96cae08257655e89cba8a2dae79259b1b89d` |
| 🎶 | musical notes | `emoji_u1f3b6.svg` | `1a1c63d5d2c9125cd2201d7ffad9268baa250684cc3a52f128f1d4b329e29022` |
| 🎤 | microphone | `emoji_u1f3a4.svg` | `8e58f4ee925adc2445106c1f55defec97a36b20b0a4a3dd8a15bb1b6a01d151a` |
| 🎧 | headphone | `emoji_u1f3a7.svg` | `9dd6e65d930cbea916662c0b876f80e4790e5fbd15d205487e79293046c2fa7a` |
| 📷 | camera | `emoji_u1f4f7.svg` | `7e0572c943b5a8d2b1e11ecebda3521f40dd37ae10578a9d9d59a8e5945a6895` |
| 📸 | camera with flash | `emoji_u1f4f8.svg` | `444879043032d99a4b0e847846c1861e042475197ff9e1451855e3153589642f` |
| 🎥 | movie camera | `emoji_u1f3a5.svg` | `87760d2946f751aa2ea2351eb3c23a3677b957a2a61c3d0a21496a9246d8f1c2` |
| 🎬 | clapper board | `emoji_u1f3ac.svg` | `6ebf25dadd1a580b846210a044801786bb0f08449b2bf74f4fde18ac8cca5394` |
| 📹 | video camera | `emoji_u1f4f9.svg` | `fd733625812d379a12ee07857da08d3ae7e90fde5755cbeeb93f06cbc914e3ae` |
| 📺 | television | `emoji_u1f4fa.svg` | `b3d570cf7e2c0aab4d9a8aaa3e9c1d2cf15ebfde2d9f61027351ec711949d054` |
| 🎮 | video game | `emoji_u1f3ae.svg` | `a67547089fcc6684047e218d8a87c429fbb17ec8db9db58b87adec30e3485a03` |
| 🕹️ | joystick | `emoji_u1f579.svg` | `15913538729911ddbd9694585f3e4c9d9caff0cdb91b2fe4905453b8d1eff9c0` |
| 💻 | laptop | `emoji_u1f4bb.svg` | `70c8a1fe3fbb6d1cb6691994a848783ec373c75f211ef73ef504a04a5868219a` |
| 🖥️ | desktop computer | `emoji_u1f5a5.svg` | `874d9c776bc7629f533cd5756b592ca3f6df1a8e1e9c5ee5c31cb38ed7362f82` |
| 📱 | mobile phone | `emoji_u1f4f1.svg` | `e363c1e6e9fa46e8064892468a5d188d4651f14dce222cd32798dd6621ba8840` |
| 📞 | telephone receiver | `emoji_u1f4de.svg` | `833445d984c55d7299c9eb2e18b71e3fd921281d42ac7e45725cee69a5061ec7` |
| ⏰ | alarm clock | `emoji_u23f0.svg` | `0a2f5a74d3472653c6cee686aa29eb358c43209212315ed54a5b3fe81f739a72` |
| ⏱️ | stopwatch | `emoji_u23f1.svg` | `2aae7bbb7c57bd411ac81416c66ff02056d141e6c6e09a317834fdbab774b3df` |
| ⌛ | hourglass done | `emoji_u231b.svg` | `b0cb20e290c53c17c223b82d48925157d2ec7a8e699d5318b615c7dd53592c27` |
| ⏳ | hourglass not done | `emoji_u23f3.svg` | `7407beaa57a12e4dab66bc8d67fc4d04f8cc6940a9852677298da2446e3c139c` |
| 📅 | calendar | `emoji_u1f4c5.svg` | `be2d062f483768d0199fe9e93680872281984eb3f302fd3cada1b246f59a5e4e` |
| 📝 | memo | `emoji_u1f4dd.svg` | `0ebf504b74f00f0f6d080b2ab3ac0c6c27199ad114819751c4b0334eb5087d6f` |
| ✏️ | pencil | `emoji_u270f.svg` | `5adac2395f2be13ba9bd93cf106597352668126d2b9ac0fa1a72f2365bdb2c60` |
| 🔍 | magnifying glass tilted left | `emoji_u1f50d.svg` | `298c6b6c93d56ae301efebd909ccfe0b991510667d2068adab4d68ee4c296a30` |
| 🔒 | locked | `emoji_u1f512.svg` | `953a5dce94ecf72594a97c2ad2ccbf4afbec2d54361b6fe228ee73081b0bbaa9` |
| 🔓 | unlocked | `emoji_u1f513.svg` | `5f20354b41510446ac8db7aeb2a7d431de5244d3ec57ddeea47f4a6a96342aa7` |
| 🔑 | key | `emoji_u1f511.svg` | `b46b78a164f2f121e1afab7cdcaf17cbd6ee068b9b04ad2b3b06459da239f33a` |
| 🔨 | hammer | `emoji_u1f528.svg` | `bee59e358c22c0d21bcf7e359035ad6d89821b4ce9843731a797dc207a3acf52` |
| 🔧 | wrench | `emoji_u1f527.svg` | `585050ccfcdaa032b836e008b71995086b4f734352cf6ab933d173e8add83976` |
| ⚙️ | gear | `emoji_u2699.svg` | `9055592dabd241ea44695b16cc27e092fbbf12e5307d6814a0054e8fe9840dcf` |
| 🔗 | link | `emoji_u1f517.svg` | `d3497f080ef330161f486fd209d5d6f2edbe9bb7971e662f806cd03b185dddf1` |
| 📎 | paperclip | `emoji_u1f4ce.svg` | `2f06a7c82d398a33dbaa9bc3c9695135338fa06480cc5516a841cd304f98d510` |
| ✂️ | scissors | `emoji_u2702.svg` | `3fc88d29fa96dad6d92f45460e4d741f54dadae361cfe092701820ae158659e1` |
| 📦 | package | `emoji_u1f4e6.svg` | `98ffe9a6c3b209d639ea2c5a29adabd9468f66d538ffd0ec56a978fe96f6b754` |
| ✉️ | envelope | `emoji_u2709.svg` | `5c65f30b8456ec49a0f9bd7fc61c3718de6a08ee139256e2eca4d01992a697ab` |
| 📣 | megaphone | `emoji_u1f4e3.svg` | `6db620c9d0580ed5cea1df90ab9039fd279014d7158f1e556df4f44e48f44a89` |
| 📢 | loudspeaker | `emoji_u1f4e2.svg` | `432d6a89fd37508d81234dcfaf2216e5578a0cd3b82ba3c4e02daff110cf2cb7` |
| 🔇 | muted speaker | `emoji_u1f507.svg` | `0a015ad1a749fdf4355cd85dabfb3dba27f1dece5224158695005f9030165580` |
| 🔋 | battery | `emoji_u1f50b.svg` | `91208eced24e0ef97ecc6e9d9a5749fe2b051ea46bd1f5e021ade2d4d8b56281` |
| 🔌 | electric plug | `emoji_u1f50c.svg` | `efc308e3b20d0aee8eb8a189172167ac1b177b0e3878c072c2af50e26b975f1b` |
| 🚀 | rocket | `emoji_u1f680.svg` | `4c01badc8952fc694b29ff2292b55965dd9ae5e22b0f94aaa68e336ae12f6d55` |
| ✈️ | airplane | `emoji_u2708.svg` | `95d4e5e64dec4cd5a68cd61116467f0ccef6471b75e729f876cc262717533018` |
| 🚗 | automobile | `emoji_u1f697.svg` | `0ed788aa0d922d69a031b7ece7e862e254b9cd07e3c7e6974e0f5ac5694cb549` |
| 🚨 | police car light | `emoji_u1f6a8.svg` | `46f362ec986749d3c64183d10ab37ad716bc274d03f15bad82d6f1026c124e6a` |
| 🎫 | ticket | `emoji_u1f3ab.svg` | `a3ee07cf256f0b5b1c541d3e3d1160e105cfbba3003e935081dff878bf3acc1c` |
| 🔮 | crystal ball | `emoji_u1f52e.svg` | `7f71c138a7a0a561e279126c008e1dc9a0b5cedebd2571200e0e30345e464aab` |
| 🪄 | magic wand | `emoji_u1fa84.svg` | `e1409873d41052aaa2c3408bea9dde1c19989d8fa80fbf79901ec38ebfbeb441` |
| 🧩 | puzzle piece | `emoji_u1f9e9.svg` | `334f25f98c0440ec9035e05ae7da6bc7f04faac89440a9b31ecd22d0dd00f499` |
| 💣 | bomb | `emoji_u1f4a3.svg` | `c2f85c8f8459ab60348e6cd178caaec8d4373a727a17ce1bdf85a0453d878aa5` |
| 🎆 | fireworks | `emoji_u1f386.svg` | `b4c1ba902c69a69884c3dd2115d58375a3f1e703e557b687b6d0d7cda17f20d5` |
| 🎇 | sparkler | `emoji_u1f387.svg` | `d4a286d427b4c0e7befe96bf102475973610ea2031115fc6679b0189d0487620` |
| 🎃 | jack-o-lantern | `emoji_u1f383.svg` | `f9dc607cec01776bca17deb18f991af736ee3dc634745df11a54d627dbd2342a` |
| 🎄 | Christmas tree | `emoji_u1f384.svg` | `647fdaff3ebaba62da2dc3943079fc149ba703ed07fde08badd352b53369e161` |
| 🛒 | shopping cart | `emoji_u1f6d2.svg` | `6773a80a0d4a26ce05444bd672e5f19b0df2bc108ea38e3b71c0404bc2bdfbc8` |
| 🎓 | graduation cap | `emoji_u1f393.svg` | `c745a778a961decac4b86dcc0a7a9f0df2e376380ecdaa7f528e5662ade6c147` |
| 💼 | briefcase | `emoji_u1f4bc.svg` | `931101c404350819a2ef5eda3229676deece5e0e1de2af75d292675ced17ae12` |
| 🌍 | globe showing Europe-Africa | `emoji_u1f30d.svg` | `873feb50c7ac2bc1bd22e473de017be0c3c76662def7df423d0cfff0fc3f44b7` |
| 🏠 | house | `emoji_u1f3e0.svg` | `6bde40d9c8046b4e774dafdaaaa935d13ccfa06cc2fd35042548783c21a5489e` |
| ☀️ | sun | `emoji_u2600.svg` | `822abba4f2e39d9059d85964116b1f9300e04320ee1a9e5af09831bf2f8c82df` |
| 🌞 | sun with face | `emoji_u1f31e.svg` | `0acc8479fc35bc74c724d8a334112c13af10c79c539b2fe0cc0e8a224dda66a5` |
| ⛅ | sun behind cloud | `emoji_u26c5.svg` | `92de527da9cf3f6df0bfd48ab9f23680ebbe062a934ddd26af8c95af5d1f9b26` |
| ☁️ | cloud | `emoji_u2601.svg` | `4dde5292dd6683efa9288a78cae3ca029c340cfa544af8ef583f38ca26f610b2` |
| 🌧️ | cloud with rain | `emoji_u1f327.svg` | `a0ec117c2afb64f206c81b4fa9c75ef333ba74e56ec4965be3d861f0b1aa48f9` |
| ⛈️ | cloud with lightning and rain | `emoji_u26c8.svg` | `eeed92a78babb43d750902be6ebec80aa0e5b796b0e9a287840f8cbeccf24f0d` |
| ❄️ | snowflake | `emoji_u2744.svg` | `55c9ed52bd0ed4595b07ab0f0695b418256ebc963c214fc3d19efff58f44b419` |
| ☃️ | snowman | `emoji_u2603.svg` | `48286c8047b9f82630c465e04a10909db3940b5034c32f48ec521b17fa23de71` |
| 🌈 | rainbow | `emoji_u1f308.svg` | `23a80becfb38d89ebf3ab8aa57136dce162bc74daac358668694e07499101fba` |
| ☔ | umbrella with rain drops | `emoji_u2614.svg` | `076e2dfb86a2d61c26bf58fbfe55d36fdbca4c12b50b4c35fbfe03ffa8184219` |
| ⚡ | high voltage | `emoji_u26a1.svg` | `411cd100c1cfb2106ca16b7a27c1571ccc758af74a137506198e6dfc06d4dd0e` |
| 🌪️ | tornado | `emoji_u1f32a.svg` | `26d20aa4187f33806f83fb72d57bfb4d4808fbcb8c29601333b49932623d7302` |
| 🌊 | water wave | `emoji_u1f30a.svg` | `7b0fc7d603b6c324a79f2ed4c0bcb4b0ed9d39ab28811f5e51efa5de182aca01` |
| 💧 | droplet | `emoji_u1f4a7.svg` | `d4751fed323d453bc85a3366c01f1a0bf0f5ca5260bf48e6eb4b150c2af86dfa` |
| 🌙 | crescent moon | `emoji_u1f319.svg` | `b70dac08f53b2761a1eb3c0b9272f61109f7203373e78e2e1fe91e15032f642c` |
| 🌕 | full moon | `emoji_u1f315.svg` | `e4cf3abb1ce4147dc336e07bf3cd7b6017c43f214986c6d5def978fc6d8a1e00` |
| ☄️ | comet | `emoji_u2604.svg` | `b1a772fefd26b5d1019446f69d0692a34ae6dc91bd33b2563999ca4bb9bbf5ee` |
| 🍀 | four leaf clover | `emoji_u1f340.svg` | `47fb8b8ac5fa2e2335ad45de12dd098216306962731651590dd9cc342754e8a7` |
| 🌱 | seedling | `emoji_u1f331.svg` | `cd0992fa3de629e3887cdf003f879875a9dfa6041a81072055fd0e92a6b5eca7` |
| 🌹 | rose | `emoji_u1f339.svg` | `95c4efb92aace037a90e56a319b277f83f4d590c5fa04c6faa288f1382d99fbf` |
| 🌻 | sunflower | `emoji_u1f33b.svg` | `95c16aa44685e1a0999a0b9739a485aee2468983ea2bd9f59b5a97e4a492ed56` |
| 🌸 | cherry blossom | `emoji_u1f338.svg` | `587438199f316790a9a0f614dcdd7347cccdf4acd8e9ef648d34572b185f2508` |
| 🌷 | tulip | `emoji_u1f337.svg` | `903a426ac185391cf7801b878333aed734692676f7be02a1793f2c3292ab6c9b` |
| 🌴 | palm tree | `emoji_u1f334.svg` | `85e649578a99e5a6cb437798fcd9ed1a3ecd592fc4da924e42333d6698ad08f6` |
| 🍁 | maple leaf | `emoji_u1f341.svg` | `ff4f353de393f0d20b864fa2c2c326be3cce1212dfc6b4006f85fef2dd1cfaac` |
| 🌵 | cactus | `emoji_u1f335.svg` | `057839097f1e6591510af8f199c5aee3e71c28ceb40155fcfc65894bfb5b0913` |
| 🍕 | pizza | `emoji_u1f355.svg` | `7f9ce32866b27bc9af776d92b8cf536588622da865bb8f8a9a4a3153d9fcfe59` |
| 🍔 | hamburger | `emoji_u1f354.svg` | `9740d58ee175edceb7d92f8d3c09ed3036948da766ab48558dd16f620095aff8` |
| 🍟 | french fries | `emoji_u1f35f.svg` | `89414326a10dbae985cb9c0bcc246aeb6070a1da63e183d8fae4781ee58f6d15` |
| 🌭 | hot dog | `emoji_u1f32d.svg` | `344b3d0cb94f9f2cbf1fa716648c40c774cf6abd198f7b641176db1cd9039fb3` |
| 🌮 | taco | `emoji_u1f32e.svg` | `2bb7cf2db1abd3ad49215fe6b6ceb762fb6a01f15d1deb3eb72deb850e4ede32` |
| 🍿 | popcorn | `emoji_u1f37f.svg` | `cfed47ccbf1c8b630939396d5ba1b5fcc8ebf988b71bd46943c681c2a55f96c7` |
| 🍩 | doughnut | `emoji_u1f369.svg` | `57a7068209a8c8eed4a1b2e0ac46191f7d7ce8388ae9407dbcefb9196ccebcd1` |
| 🍪 | cookie | `emoji_u1f36a.svg` | `9f2fd0025486bf77d439d53bab70480d5207fc198efeff2649a16fe52742cb06` |
| 🍦 | soft ice cream | `emoji_u1f366.svg` | `81e0729e6deb5ececc6aa8776a5afa42a7fd11b3f1de5a062646bad2dd50deda` |
| 🍭 | lollipop | `emoji_u1f36d.svg` | `21a8163483b2c857752d83e18072b4ba4bf00a76cfd82a9d4524ffc650ea0739` |
| ☕ | hot beverage | `emoji_u2615.svg` | `5830ae818458ee3c51208af6196a8a6c3d2a27e652aed2380c0b26a39d13d9dc` |
| 🥤 | cup with straw | `emoji_u1f964.svg` | `edc9043ddb224075ea0a02190be75c3e6cebe2fb17928747788e2fdf0c7bf0af` |
| 🍺 | beer mug | `emoji_u1f37a.svg` | `6e3708236197354bceda8b9ab5c5d48779be34fbbb9191acfc74ffc68a20ae35` |
| 🍻 | clinking beer mugs | `emoji_u1f37b.svg` | `e0f800b7181ab1aa4efa184e6dd099c2a3975d76a1da9fff256c9e320714d9df` |
| 🥂 | clinking glasses | `emoji_u1f942.svg` | `afa6ec7b2e586d5e536063ac97e13e4091a09488766996c48cb1741904224571` |
| 🍾 | bottle with popping cork | `emoji_u1f37e.svg` | `41645306f04a3fe6f0c7cd9017831394509b2b5d8f04e67ef1920625cd8adcbe` |
| 🍎 | red apple | `emoji_u1f34e.svg` | `b74174d580462c259f2fb0cdceeb3734203cca15f669c5d9c18fc9f2336586a4` |
| 🍌 | banana | `emoji_u1f34c.svg` | `e717415500e23f4119d53ea72b9df6434cfd126a0078d3da7d8a670dc360fea2` |
| 🍉 | watermelon | `emoji_u1f349.svg` | `a76c1229d2473993fee28ba7fd50e9d24679589bbf0315f6cd2f0c0df5f67aa5` |
| 🍓 | strawberry | `emoji_u1f353.svg` | `34ac09e00cee6975c054bebcfe5ac043e2e8adc6c158e551277fbd236dc1b37f` |
| 🥑 | avocado | `emoji_u1f951.svg` | `edd1c43fc996c8755a14f6395e34b13080aada58c01f8a785003d2254a4a9145` |
| 🍒 | cherries | `emoji_u1f352.svg` | `1c6d556671d88547006b13d8e06b4f33a9bd84aacf96303dbff4cbecbf3cf0be` |
| 🌶️ | hot pepper | `emoji_u1f336.svg` | `46f99c75f5e7f49c7bdfa9460c05a68f8054e7f9d691f51de4a22e14dbfc2666` |
| 🐶 | dog face | `emoji_u1f436.svg` | `bed8ea61ae55ed250eb9c843f7e6a6557998ffaa342b20496464ce713b4b5f69` |
| 🐱 | cat face | `emoji_u1f431.svg` | `fbb19611e927d40ff0188f5d4da8457e8d83faeb18a3adc66d91cb5ef17f2f1c` |
| 🐰 | rabbit face | `emoji_u1f430.svg` | `3d05f0978f50a17e13d7e079a9227c4d384d142e35053cf6af8b804e8f34d83e` |
| 🦊 | fox | `emoji_u1f98a.svg` | `9e5321b6dc5e5e7fbcf21994e063f30d2770b6ec41b88ee4543eb84e90934bcd` |
| 🐻 | bear | `emoji_u1f43b.svg` | `6c076101b2efbd2600b61a50d59f8acbc4f46cc03f65bf2476d118654099b054` |
| 🐼 | panda | `emoji_u1f43c.svg` | `45d6fb0bc07b52aa9d10dfd7988927704d467989ebab6dcf0979a775ebf346a7` |
| 🐯 | tiger face | `emoji_u1f42f.svg` | `de4c2d6c7db52fcb01f335f76e53d28b5001244c9280e1e069a01285bbd81200` |
| 🦁 | lion | `emoji_u1f981.svg` | `e5b0bd579e46dd80cd1fea49968cbde22b083c38a943a271a61721beadcbfbe1` |
| 🐷 | pig face | `emoji_u1f437.svg` | `43957c05cab200c776ab7bb466160ac91ed6b7983600d3661a200f1d82edd2f2` |
| 🐸 | frog | `emoji_u1f438.svg` | `c1f8e79a9862f758a54c4697f4413b1dc66f88a7db5d0ced937f763e0f8b3880` |
| 🐵 | monkey face | `emoji_u1f435.svg` | `489518e3628ebd20c59e15416daac03cd3fa4fb4bc43299a5f8fb3dcfd664489` |
| 🐧 | penguin | `emoji_u1f427.svg` | `f3c214281f152adf8fa8dc15450dbc09a172dc0bf08c6a05d3d55d8143566cce` |
| 🐤 | baby chick | `emoji_u1f424.svg` | `b61043be2b2c4c6e272578b8dc8553663e75d910103cfc53e20c2ce3820d2075` |
| 🦄 | unicorn | `emoji_u1f984.svg` | `9822ca09b90d6939eca361661cef57a36fa6b658ea00738004fca5404aa18b59` |
| 🐉 | dragon | `emoji_u1f409.svg` | `2eb3da8e57b15d2db36bc95f1d8031314429c4c108fa97fc6d14d7cacc0fbbee` |
| 🦖 | T-Rex | `emoji_u1f996.svg` | `bef7513c2ab847ace16cd0e32e8d02e725bba85bda544da484b6278d6356d92f` |
| 🐍 | snake | `emoji_u1f40d.svg` | `2c9c6cad74380ded9822b51020176ac67061820d001cf5e149636ddbdf8de940` |
| 🐢 | turtle | `emoji_u1f422.svg` | `92fa4a62fbaa8c43ee36109234ab6bda6bc4e62170d18d4db516cdb9c51dd02d` |
| 🦋 | butterfly | `emoji_u1f98b.svg` | `03a81ca88bd120c65c3ceafd770c036fe046ddc8ba1a992b220bb2ea56c826d7` |
| 🐝 | honeybee | `emoji_u1f41d.svg` | `74ee5e4a6515cf61de48b7c30baf381fd5be9cba2051b4cf27f63d0d714785fe` |
| 🐙 | octopus | `emoji_u1f419.svg` | `ff8e1bded06f565c35bf57fee9ea76bce84060a71265c1158b290c8f76d25c44` |
| 🐠 | tropical fish | `emoji_u1f420.svg` | `0299e5cfc67c1ae545810c74d99a76ea86d7b2d4b025ef08d0182b81ddf1e618` |
| 🐬 | dolphin | `emoji_u1f42c.svg` | `ae5cd5aa6aef050c6f1a9ad2fc34be3fa71694747a97cd0e9ecf1df9429a1ca1` |
| 🦈 | shark | `emoji_u1f988.svg` | `59d50363b11148f097601369f9d03e5fd9858b13b88aa8bc59106e5033a634ac` |
| 🦉 | owl | `emoji_u1f989.svg` | `b5a6bbda5fbd37feffdd454691c5fb7c346bd910908dc21685a8e7e400bc3521` |
| 🐾 | paw prints | `emoji_u1f43e.svg` | `98b1c83f8f75757b2ed7c37bb1bf6b8dc286f7b97bebe5014762163f4a4f64ca` |
| ⚽ | soccer ball | `emoji_u26bd.svg` | `07f69528d790b680f6ea4d07afa9d21b9e4a6670cbcc7b9749cb192c175510d5` |
| 🏀 | basketball | `emoji_u1f3c0.svg` | `5d908316a564b3dc295b7d734098aedc95264520025e3d0da6b5f6d3016c61ec` |
| 🏈 | american football | `emoji_u1f3c8.svg` | `ba93f5983365f3424c708dd17a1bc08482c427ca408fc764f1c9ac7e9de96eeb` |
| 🎾 | tennis | `emoji_u1f3be.svg` | `b29a39b365f454efcc88d505c47d5e4cbc6331dd9e526ed560605a57cd4e3a3f` |
| 🥊 | boxing glove | `emoji_u1f94a.svg` | `82e587a1261015096431a0b9e28451604843d3111ce39fc06e623a64817f5656` |
| 🥅 | goal net | `emoji_u1f945.svg` | `2079c1b069ad69217442c3e23038fd3afda05c4a60dd4a13840103da68f3c049` |
