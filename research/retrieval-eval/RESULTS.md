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
ne vakalar ne arama değişti. Yanlış bir vaka bulunmadı.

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

Cevabı olmayan sorularda bulunacak olgu yok, bu yüzden "geçti/kaldı" bir şey söylemez. Bu vakalarda gerileme,
modelin boşuna daha çok metin okumasıdır: bulunan token ve kaynak not sayısı.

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
  `para-bread-oven`): dolgu kelimeleri dışında sorunun hiçbir kelimesi hiçbir notta yok, kaynak listesi boş. Tohum not olmayınca bağ
  genişletmesi de çalışmaz.
- **İlgisiz notlar bulundu** (kalan 10): ortak bir kelime yanlış notu getirdi. `para-hayvan` "birlikte"
  yüzünden Skywalker X8'i, `para-curuk` "hekim" yüzünden kan tahlilini, `para-kenara-para` "para" yüzünden
  halı saha notunu, `para-maas` "zaman" yüzünden günlükleri buldu.

Günlük kategorideki 4 kazanç anlamla değil **ekle** ilgili. Kelime araması sorunun kelimesini önek olarak
arar, soru notun kelimesinden uzun çekimliyse tutmaz: "sahibinin" ↔ "sahibi", "vitaminim" ↔ "vitamini",
"internetin / taahhüdü" ↔ "internet / taahhüt", "asicste" ↔ "Asics'te". Bu tür kaçaklar bir model olmadan,
kök bulmayla da kapanabilir; denenmedi.

## Karar ölçütünün ilk satırı

"40 yeni vakada hibrit + bağ, kelime + bağdan iyi":

| Koşul | Ölçülen | Sonuç |
| --- | --- | --- |
| `paraphrase`'da en az 4 vaka fazla | 20 fazla (0/20 → 20/20) | geçti |
| `plain`'de gerileme yok | 16/20 → 20/20, kayıp 0 | geçti |
| eski 22 vakada gerileme yok | 20/22 → 21/22, kayıp 0 | geçti |
| `none`'da gerileme yok | token 802 → 1599 (yaklaşık 2 kat), kaynak not 7,2 → 13,0; 6 vakanın 5'inde token arttı | **okumaya bağlı** |

`none` satırı iki türlü okunabiliyor ve karar buna bağlı:

1. **Gerileme = boşuna okunan metin** (yukarıdaki tanım). Artış küçük değil, iki kat. Koşul tutmuyor, satır
   geçmiyor: karar **"kaldır"**, telefon ölçümü (b) koşulmaz.
2. **Gerileme = geçen bir vakanın kalması.** `none` vakası kalamaz, koşul kendiliğinden tutuyor. Satır geçer;
   (b) hâlâ ölçülmelidir, tek başına "telefona koy" demek değildir.

Tanımlı ölçü token ve kaynak not olduğu için satırın düz okunuşu birincisidir. Buna karşı bilinmesi gereken:
bu artış yeni değil. `none` vakaları yazıldığında da aynıydı (600 → 1349, `research/memory-eval/RESULTS.md`),
yani birinci okumada hibrit arama bu satırı kalite ne olursa olsun geçemezdi. Nedeni de `none`'a özgü değil:
vektör araması ne kadar uzak olursa olsun en yakın 20 parçayı getirir, bu yüzden hibrit her soruda yaklaşık 12
not okutur (Günlük vakalarda da 745 → 1649 token). Fazla metnin yanlış cevaba yol açıp açmadığı ölçülmedi.

Hangi okumanın geçerli olduğuna Ayberk karar verir. O zamana kadar (b) koşulmaz.

## Sınırlar

- Vakaları ve notları bir yapay zekâ yazdı; gerçek bir vault'tan ve gerçek sorulardan gelmiyorlar.
- Sayılar küçük: kategori başına 10–20 vaka, 6 `none`.
- Başka sözle vakaları tanım gereği kelime aramasının bulamayacağı sorular. 0/20 beklenen sonuçtur ve gerçek
  kullanımda bu tür soruların ne sıklıkta sorulduğunu söylemez.
- 20/20 kolay bir vault'ta alındı: üretilmemiş 64 not ve birbirine benzeyen 300 günlük var, hibrit arama ise
  12 parça getiriyor. Doğru not, hibrit + bağın başka sözle vakalarında 9 kez birinci, 8 kez ikinci, 3 kez 4–6. sıradaydı.
  2 000 notluk bir vault'ta daha çok rakip olur, oran düşebilir.
- Ölçülen, olgunun bağlama girmesidir; modelin doğru cevap vermesi değil. Telefonda fazladan ~750 token'ın
  okunma süresi de ölçülmedi.
- Bağlı notlar yalnız eski 12 vakada sınanıyor. 40 yeni vakada bağ hiçbir modda sonuç değiştirmedi.
