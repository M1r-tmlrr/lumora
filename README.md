<p align="center">
  <img src="crates/app/assets/icon/lumora-256.png" width="96" alt="Lumora">
</p>

<h1 align="center">Lumora</h1>

<p align="center">
  Windows için hafif, hareketli (video) duvar kağıdı oynatıcısı.
</p>

<p align="center">
  <a href="../../releases/latest"><b>⬇ Son sürümü indir</b></a>
</p>

---

## Özellikler
- 4K mp4 / webm videoları masaüstü simgelerinin arkasında oynatır
- Her ekrana ayrı duvar kağıdı; aynı video birden çok ekranda tek çözücüyle oynar
- Düşük kaynak kullanımı: iki ekranda 4K yaklaşık 130 MB RAM ve ~%0,5 CPU; üstü kapanınca durur, çözücüyü bırakır
- Keskinleştirme (AMD CAS) ile ekran çözünürlüğüne kaliteli ölçekleme
- Ayarlar uygulaması ile oynatıcı ayrı süreçler: ayarlar kapalıyken yalnızca küçük oynatıcı çalışır

## Gereksinimler
- Windows 10 / 11 (64 bit)

## Derleme
[Rust](https://rustup.rs) ve Visual Studio Build Tools (C++) gerekir.

```powershell
powershell -ExecutionPolicy Bypass -File tools\release.ps1
```

Çıktılar: `target\release\lumora.exe` (ayarlar) ve `target\release\lumora-player.exe` (oynatıcı). İkisi aynı klasörde durmalı.

## Lisanslar
Arayüz yazı tipi Bricolage Grotesque, SIL Open Font License altındadır (`crates/app/assets/fonts/OFL.txt`).
