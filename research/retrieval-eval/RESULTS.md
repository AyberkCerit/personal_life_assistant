# Bağlantı genişletmesi: arama değerlendirmesi (2026-10-18)

Soru: asistanın bağlamına, bulunan en iyi notların `[[bağlantı]]` verdiği notları da eklemek, cevabın
bağlama girme oranını artırır mı?

```bash
$env:PLA_LLAMA_SERVER = "C:\dev\PLA\research\f1-model-eval\bin\llama-server.exe"
$env:PLA_EMBED_MODEL = "$env:LOCALAPPDATA\PLA\models\embeddinggemma-300M-Q8_0.gguf"
cargo run --release -p pla-core --example retrieval_eval -- <etiket>
```

Düzenek uygulamanın kendi `qa::context::build_with` fonksiyonunu çalıştırır ve bir vakadaki her olgunun
modelin okuyacağı metinde (son 48 saat + bulunan parçalar) olup olmadığına bakar. Model cevabı ölçülmez,
yalnız cevabın bağlama girip girmediği ölçülür. Embedding modeli gerçek EmbeddingGemma 300M Q8_0'dır.

Vault ve vakalar `crates/pla-core/tests/retrieval/vault.json` dosyasında: 36 elle yazılmış not (projeler,
İHA seçimi, dersler, kişiler, spor, bütçe, dikkat dağıtıcılar) ve kişisel bir vault'taki gibi aynı
konulardan söz edip aynı merkez notlara bağlanan ama hiçbir olguyu içermeyen 300 üretilmiş günlük not.
22 vaka var. **Bağlı** (12): cevap, sorunun adını verdiği notun bağlandığı bir notta. **Doğrudan** (10):
cevap, sorunun adını verdiği notta.

## Sonuç

| Mod | Bağlı | Doğrudan | Toplam | Ort. bulunan token | Ort. süre |
| --- | --- | --- | --- | --- | --- |
| kelime | 7/12 | 10/10 | 17/22 | 1143 | 0.8 ms |
| kelime + bağ | **10/12** | 10/10 | 20/22 | 1328 | 1.3 ms |
| hibrit | 10/12 | 10/10 | 20/22 | 1316 | 2.5 ms |
| hibrit + bağ | **11/12** | 10/10 | 21/22 | 1472 | 2.9 ms |

Bağ genişletmesi doğrudan vakaların hiçbirini bozmadı. Bağlı vakalarda kelime aramasında +3, hibrit
aramada +1 kazandırdı. Maliyeti soru başına yaklaşık 150–185 token (bulunan payın %8–9'u) ve 1 ms'den az.
Embedding modeli indirilmeden önce (yalnız kelime araması) kazanç en büyük.

## Denenenler (`results/`)

| Etiket | Ayar | Bulgu |
| --- | --- | --- |
| `v1` | yalnız 36 not | Ölçüm değil: vault küçük, her şey bağlama sığıyor, temel arama zaten 22/22'ye yakın. |
| `v2-daily` | + 300 günlük; giden **ve gelen** bağlar, 2 tohum | Hiç kazanç yok. Merkez notların geri bağlantıları yüzlerce günlük; soruya benzedikleri için cevabı tutan notun yerini aldılar. |
| `v3-out-s2` | yalnız **giden** bağlar, 2 tohum | +3 / +1. Seçilen ayar. |
| `v3-out-s4` | yalnız giden bağlar, 4 tohum | Ek kazanç yok, ~100 token fazla. |
| `final` | seçilen ayar, sabitlenmiş kod | `v3-out-s2` ile aynı. |

## Kalan hatalar

- `linked-iha-rapor`: cevap iki adım uzakta (soru "bitirme projesi danışmanı", cevap danışmanın notunda;
  proje notu üretilmiş günlükler yüzünden ilk iki sonuca giremiyor). İki adımlık genişletme denenmedi.
- `linked-pla-yayin` (yalnız kelime): yine iki adım (günlük → PLA → Yol Haritası). Hibrit arama buluyor.

## Okurken dikkat

Vakaları, üretilmiş günlükleri ve algoritmayı aynı kişi (Claude) yazdı. Vakalar algoritmadan önce yazıldı,
ama vault'un bağlantı yapısı gerçek bir vault'tan daha düzenli olabilir. Asıl doğrulama gerçek bir vault
üzerinde, gerçek sorularla yapılmalı. Asistan değerlendirmesinin (`research/nl-eval`) vakalarında hiçbir
notta `[[bağlantı]]` olmadığı için genişletme onların bağlamını değiştirmez; o koşu tekrarlanmadı.

# Telefonda anlamsal arama gerekli mi: kalite ölçümü (2026-12-22)

Soru: telefona ikinci bir model (EmbeddingGemma) koymaya değecek kadar, hibrit arama + bağ kelime araması +
bağdan iyi mi? Bu bölüm yalnız kaliteyi, bilgisayarda ölçer. Telefondaki bellek, süre ve ısı ölçülmedi.

```bash
# Linux, NVIDIA GPU. llama-gpu.sh, Ollama ile gelen CUDA'lı llama-server'ı çağıran üç satır:
#   export GGML_BACKEND_PATH=/usr/local/lib/ollama/cuda_v12/libggml-cuda.so
#   export LD_LIBRARY_PATH=/usr/local/lib/ollama:/usr/local/lib/ollama/cuda_v12:$LD_LIBRARY_PATH
#   exec /usr/local/lib/ollama/llama-server "$@" -ngl 99
export PLA_LLAMA_SERVER=/path/to/llama-gpu.sh
export PLA_EMBED_MODEL="$HOME/.local/share/PLA/models/embeddinggemma-300M-Q8_0.gguf"
cargo run --offline --release -p pla-core --example retrieval_eval -- m6-phone

# dondurmadan önceki vault, yalnız eski 22 + 6 vaka
git show 5f1ebc5:crates/pla-core/tests/retrieval/vault.json > /tmp/vault-before.json
cargo run --offline --release -p pla-core --example retrieval_eval -- m6-before --fixture=/tmp/vault-before.json
```

Koşular RTX 4050'de yapıldı: `nvidia-smi` koşu sırasında `llama-server`'ı 496 MiB ve %80'e varan GPU
kullanımıyla gösterdi. `m6-phone` iki kez koşuldu, iki jsonl bayt bayt aynı.

## Vakalar nasıl yazıldı ve donduruldu

40 yeni vaka ve gereken 28 not, arama kodunu ve yöntemini görmeyen bir alt agent'a yazdırıldı ve hiçbir
sonuç görülmeden commit'lendi (`2e5f541`, `test(recall): freeze the phone retrieval cases`). Sonuçtan sonra
ne vakalar ne arama değişti. Açıkça yanlış bir vaka bulunmadı; üçü tartışmalı (Sınırlar'da), yine de sayıldı.

- **Başka sözle** (`paraphrase`, 20: 14 TR, 6 EN): soru, cevabı tutan notla ortak kök taşımaz ("kalorifer" ↔
  "petek", "guarantee" ↔ "warranty").
- **Günlük** (`plain`, 20: 16 TR, 4 EN): telefonda sorulacak türden kısa, bazısı Türkçe karaktersiz sorular.

Eski 22 vaka (Bağlı, Doğrudan) ve cevabı olmayan 6 `none` vakası da aynı koşuda. Karar ölçütü ölçümden önce
yazılmıştı.

## Sonuç (`m6-phone`)

| Mod | Bağlı | Doğrudan | Başka sözle | Günlük | Toplam | Ort. bulunan token | Ort. süre |
| --- | --- | --- | --- | --- | --- | --- | --- |
| kelime | 7/12 | 10/10 | 0/20 | 16/20 | 33/62 | 720 | 1.3 ms |
| kelime + bağ | 10/12 | 10/10 | 0/20 | 16/20 | 36/62 | 824 | 2.2 ms |
| hibrit | 10/12 | 10/10 | 20/20 | 20/20 | 60/62 | 1479 | 2.1 ms |
| hibrit + bağ | **11/12** | 10/10 | **20/20** | **20/20** | 61/62 | 1580 | 2.4 ms |

Süre soru vektörünü içermez. Başka sözle vakaları dile göre: kelime modları TR 0/14, EN 0/6; hibrit
modlar TR 14/14, EN 6/6.

Cevabı olmayan sorularda bulunacak olgu yok, bu yüzden "geçti/kaldı" bir şey söylemez. Onun yerine modelin
ne kadar metin okuduğu yazıldı: bulunan token ve kaynak not sayısı.

| Mod | `none` vakaları | Ort. bulunan token | Ort. kaynak not |
| --- | --- | --- | --- |
| kelime | 6 | 665 | 6,3 |
| kelime + bağ | 6 | 802 | 7,2 |
| hibrit | 6 | 1454 | 12,0 |
| hibrit + bağ | 6 | 1599 | 13,0 |

Eklenen 28 notun etkisini ayırmak için aynı kod eski vault'ta da koşuldu (`m6-before`):

| Mod | Bağlı | Doğrudan | Ort. bulunan token (22 vaka) | `none`: token | `none`: kaynak not |
| --- | --- | --- | --- | --- | --- |
| kelime | 7/12 | 10/10 | 1143 | 443 | 5,0 |
| kelime + bağ | 10/12 | 10/10 | 1328 | 600 | 6,0 |
| hibrit | 10/12 | 10/10 | 1316 | 1209 | 12,0 |
| hibrit + bağ | 11/12 | 10/10 | 1471 | 1355 | 13,0 |

Yeni notlar eski 22 vakanın hiçbirinin sonucunu değiştirmedi. Hibrit modlardaki sayılar önceki
`memory-p1c` koşusundan en çok 33 token ayrılıyor, geçen vakalar aynı; nedeni araştırılmadı.

## Kazanılan ve kaybedilen vakalar (hibrit + bağ, kelime + bağa karşı)

| Kategori | Kazanılan | Kaybedilen |
| --- | --- | --- |
| Bağlı | 1: `linked-pla-yayin` | 0 |
| Doğrudan | 0 | 0 |
| Başka sözle | 20: hepsi | 0 |
| Günlük | 4: `plain-ev-sahibi`, `plain-d-vitamini`, `plain-internet-taahhut`, `plain-asics-numara` | 0 |

Kayıp yok. İki modda da bulunamayan tek vaka eski `linked-iha-rapor` (iki adım uzaktaki cevap, yukarıda
anlatıldı). Başka sözle vakalarının ikisinde de kaçan yok; kelime + bağın kaçırdıkları iki türlü:

- **Hiçbir not bulunmadı** (20 vakanın 10'u; örneğin `para-kalorifer`, `para-araba-tamir`,
  `para-bread-oven`): dolgu kelimeleri dışında hiçbir notta sorunun bir kelimesiyle başlayan kelime yok, kaynak
  listesi boş. Notta aynı kök geçse bile soru daha uzun çekimliyse tutmaz (`para-tez-ofis`: "ofiste" ↔ "Ofis").
  Tohum not olmayınca bağ genişletmesi de çalışmaz.
- **İlgisiz notlar bulundu** (kalan 10): ortak bir kelime yanlış notu getirdi. `para-hayvan` "birlikte"
  yüzünden Skywalker X8'i, `para-curuk` "hekim" yüzünden kan tahlilini, `para-kenara-para` "para" yüzünden
  halı saha notunu, `para-maas` "zaman" yüzünden günlükleri buldu.

Günlük kategorideki 4 kazanç anlamla değil **ekle** ilgili. Kelime araması sorunun kelimesini önek olarak
arar, soru notun kelimesinden uzun çekimliyse tutmaz: "sahibinin" ↔ "sahibi", "vitaminim" ↔ "vitamini",
"internetin / taahhüdü" ↔ "internet / taahhüt", "asicste" ↔ "Asics'te".

### Model olmadan ne kadarı kapanır (sonuçlardan sonra denendi)

Bağımsız denetim, sorunun kelimelerini ilk 5 (ya da 4) harfe kesip aynı vakaları modelsiz koştu. Kelime + bağ:

| Soru kelimesi | Bağlı | Doğrudan | Başka sözle | Günlük | `none`: token |
| --- | --- | --- | --- | --- | --- |
| tam (bugünkü kod) | 10/12 | 10/10 | 0/20 | 16/20 | 802 |
| ilk 5 harf | 12/12 | 10/10 | 0/20 | 20/20 | 873 |
| ilk 4 harf | 12/12 | 10/10 | 0/20 | 20/20 | 1108 |

Kelime + bağ iki kesimde de hiçbir vaka kaybetmedi. Yani başka sözle dışındaki bütün kazançlara 334 MB'lık
model olmadan da ulaşılıyor; bu vakalarda modelin kendi katkısı başka sözle sorulan 20 sorudur. Bağsız modlarda
kayıp var: 5 harfte kelime 1, hibrit 2 bağlı vaka kaybetti.

Bu deneme sonuçlar görüldükten sonra, aynı vakalarda ve geçici bir kopyada yapıldı; kodda yok. Kullanılacaksa
önce yeni vakalarda ayrıca ölçülmeli.

## Karar ölçütünün ilk satırı

"40 yeni vakada hibrit + bağ, kelime + bağdan iyi":

| Koşul | Ölçülen | Sonuç |
| --- | --- | --- |
| `paraphrase`'da en az 4 vaka fazla | 20 fazla (0/20 → 20/20) | geçti |
| `plain`'de gerileme yok | 16/20 → 20/20, kayıp 0 | geçti |
| eski 22 vakada gerileme yok | 20/22 → 21/22, kayıp 0 | geçti |
| `none`'da gerileme yok | token 802 → 1599 (yaklaşık 2 kat), kaynak not 7,2 → 13,0; 6 vakanın 5'inde token arttı | **tanıma bağlı** |

Plan, `none` vakaları için "gerileme"nin ne olduğunu tanımlamadı. Token ve kaynak not ölçüsünü, ölçütler
sabitlendikten sonra, ölçüm görevini veren koordinatör ajan görev metninde belirledi; yani önceden kaydedilmiş bir ölçüt
değil. İki okuma da mümkün ve karar buna bağlı:

- **Gerileme = boşuna okunan metin.** Token iki katına çıktı, koşul tutmuyor, satır geçmiyor: karar
  **"kaldır"**, telefon ölçümü (b) koşulmaz. Aynı ölçü öbür satırlara uygulansaydı `plain` (745 → 1649 token)
  ve eski 22 vaka (1350 → 1521) da geçmezdi; onlar geçen vaka sayısıyla değerlendirildi.
- **Gerileme = geçen bir vakanın kalması.** `none` vakası kalamaz, koşul kendiliğinden tutuyor, satır geçiyor.
  (b) hâlâ ölçülmelidir; bu tek başına "telefona koy" demek değildir.

Token artışı yeni değil: `none` vakaları yazıldığında da vardı (600 → 1349, `research/memory-eval/RESULTS.md`).
Nedeni bugünkü kod: vektör araması, ne kadar uzak olursa olsun hep en yakın 20 parçayı getirir, bu yüzden
hibrit hemen her soruda yaklaşık 12 not okutur. Bu, hibrit aramanın değişmez bir özelliği değil; bir uzaklık
sınırı artışı azaltabilir. Ama temiz bir sınır zor görünüyor: `none` sorularında en yakın parçanın uzaklığı
0,56–0,77, başka sözle vakalarında doğru notunki 0,45–0,71; aralıklar çakışıyor. Fazla metnin yanlış cevaba
yol açıp açmadığı ölçülmedi.

**Karar (Ayberk, 2026-12-23):** telefonda anlamsal arama olacak; bu satırın sonucu "kaldır" değildir. Hız ve
bellek ölçümü (b), senkron denemesi (5.12) bitince yine yapılır, çünkü Task 6.7 bellek sınırını oradan alır.
Telefon (b)'nin sınırlarını kaldıramazsa konu Ayberk'e geri döner. 6.7'ye kadar arama telefonda kapalı kalır
(`SEMANTIC_ON_PHONE = false`).

(b)'ye ve 6.7'ye taşınan iki iş:

- Fazla okuma: cevabı olmayan sorularda ~800 fazla token'ın telefonda okunma süresi ve cevapları bozup bozmadığı
  ölçülmeli.
- Kelimeyi 5 harfe kesme: koda girmeden önce, bu sonuçları görmeden yazılmış yeni sorularla doğrulanmalı. Doğrulanırsa
  modelin tek katkısı başka sözle sorulan sorular olur; kesme modelin yanında ayrı bir iyileştirme olarak ele alınır.

## Sınırlar

- Vakaları ve notları bir yapay zekâ yazdı; gerçek bir vault'tan ve gerçek sorulardan gelmiyorlar.
- Sayılar küçük: kategori başına 10–20 vaka, 6 `none`.
- Başka sözle vakaları kelime aramasının bulamayacağı biçimde yazıldı: `para-maas` dışında hiçbirinde soru,
  notuyla ilk 4 harfi aynı olan bir kelime paylaşmıyor. 0/20 beklenen sonuçtur; "en az 4 fazla" koşulu da
  gerçekte "hibrit 20 vakanın en az 4'ünü buluyor mu" diye sordu. Bu tür soruların gerçek kullanımda ne sıklıkta
  sorulduğu bilinmiyor.
- Üç başka sözle vakası tartışmalı: `para-maas` ("zaman" ↔ "zamanlı" ortak kök), `para-gram` ("gram" ↔ "g")
  ve `para-evlilik` ("kız kardeşim" ↔ "ablam"). Hepsi sayıldı; onlarsız sonuç 0/17 → 17/17, `plain` aynı.
- Vault küçük: üretilmemiş 64 not ve birbirine benzeyen 300 günlük. 20/20 yine de çok parça okunmasından gelmiyor:
  yalnız vektör sıralamasında doğru not başka sözle vakalarının 19'unda birinci, birinde ikinci. Denetim 183
  not daha ekleyince başka sözle ve günlük 20/20 kaldı. 2 000 notluk bir vault ölçülmedi.
- İki katlık okuma maliyeti vault'un boyuna bağlı: aynı 183 notla `none` 1468 → 1768 token oldu (1,2 kat), çünkü
  kelime araması da daha çok ilgisiz not buldu.
- Ölçülen, olgunun bağlama girmesidir; modelin doğru cevap vermesi değil. Telefonda fazladan ~750 token'ın
  okunma süresi de ölçülmedi.
- Bağlı notlar yalnız eski 12 vakada sınanıyor. 40 yeni vakada bağ hiçbir modda sonuç değiştirmedi.

## Telefonda ne kadar metin okunsun (M6 Task 6.7, 2026-12-26)

Anlamsal arama her soruda payı doldurur; telefon bulunan metni o sırada iki kez okuyordu (karar ve cevap, ~45 token/s) ve ilk denemede ilk kelime ~40 s yerine ~95 s sonra geldi. `retrieval_eval --found=<token>` aynı 62 vakayla (bellek dosyaları dahil) paya üst sınır koyunca (`results/m6-found-*.jsonl`):

| Üst sınır | Kelime + bağ, bulunan / 62 | Ort. token | Hibrit + bağ, bulunan / 62 | Ort. token |
|---|---|---|---|---|
| 400 | 31 | 258 | 51 | 371 |
| **600** | 34 | 371 | **55** | 571 |
| 800 | 35 | 479 | 58 | 768 |
| 1000 | 36 | 576 | 60 | 965 |
| 1300 | 36 | 700 | 60 | 1242 |
| yok (masaüstü) | 36 | 824 | 61 | 1580 |

Önce 800 seçildi, sonra 600 (`engine::PHONE_FOUND_TOKENS`): metin artık bir kez okunuyor, ama ısınmış telefonda 800 ile araçsız cevap 49 s'de başladı (sınır 45), 600 ile 43,7 s'de (`../mobile-spike/RESULTS.md`, Task 6.7). 600 ile hibrit + bağ 55 vaka buluyor, kelime araması kendi payının tamamıyla 36. Sınır: sayı, sınanan sorularla aynı sorularda seçildi; masaüstünde pay değişmedi.
