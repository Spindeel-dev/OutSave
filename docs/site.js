{
const $=i=>document.getElementById(i);

/* ---------- Language ---------- */
const PL={
nFeatures:'Funkcje',nInstall:'Instalacja',
h1:'Wciśnij F8. Ostatnia minuta zapisana.',
lead:'OutSave działa w tle, kiedy grasz, i pamięta, co się przed chwilą stało. Jeden klawisz robi z tego klip, od 15 sekund do 20 minut.',
get:'Pobierz na Windows',port:'Wersja bez instalacji',free:'Darmowy, z otwartym kodem. Windows 10 (od 1803) i 11.',
appH:'Wszystkie klipy w jednym miejscu, według gier',
appP:'Klipy to zwykłe pliki MP4 na Twoim dysku. Szukaj, oznaczaj gwiazdką najlepsze albo zaznacz cały wieczór i usuń za jednym razem. Usunięte klipy czekają 30 dni w koszu.',
edH:'Przytniesz bez innego programu',edP:'Przytnij, podziel, zmień prędkość albo zrób pionowy na telefon. Gra, mikrofon i Discord mają osobne ścieżki, więc ściszysz kolegów, a strzał zostanie.',
moH:'Połącz najlepsze w jeden film',moP:'Z każdego klipu wybierz fragment, dodaj przejścia i własną muzykę, i zapisz jeden plik.',
sample:'Klipy na tych obrazkach są przykładowe.',
ftH:'Nie wchodzi Ci w drogę',
ft1:'Nagrywa osobny układ w karcie graficznej (NVIDIA, AMD albo Intel), więc obraz nie musi przechodzić nieskompresowany przez procesor i pamięć.',
ft2:'Nic nie jest dodawane do kodu gry. Instalator ma około 5 MB, a minuta w 1080p i 60 FPS zajmuje około 120 MB.',
a1:'Rundy w CS2 zapisują się same',a2:'Dwa zabójstwa, ace albo co tam wybierzesz, i z rundy robi się klip bez wciskania czegokolwiek.',
b1:'Prosto na Twój serwer Discord',b2:'Wybierz kanał i kliknij Wyślij. Jeśli klip jest za duży, najpierw powstanie mniejsza kopia.',
c1:'Inne ustawienia dla każdej gry',c2:'30 sekund w 120 FPS do CS2, 10 minut do Minecrafta. OutSave przełącza się, gdy gra startuje.',
d1:'Długie nagrania też',d2:'F9 zaczyna, a F10 kończy nagranie dowolnej długości.',
e1:'Ostrzejszy obraz, ten sam rozmiar',e2:'HEVC i AV1, jeśli Twoja karta umie je nagrywać. Gry w HDR dostają zwykłe kolory, które wszędzie wyglądają dobrze.',
f1:'Stream Deck i profil Discord',f2:'Osiem przycisków na Stream Decka i status na profilu, który pokazuje, co nagrywasz.',
g1:'Sam się aktualizuje',g2:'Nowe wersje instalują się, kiedy nie grasz. Możesz to wyłączyć.',
h1x:'Bez konta, reklam i śledzenia',h2x:'Klipy nie opuszczają Twojego komputera, dopóki sam ich nie wyślesz.',priv:'Polityka prywatności',
fmH:'Masz serwer FiveM? Niech sam zapisuje klipy',
fmP:'Dodaj jeden darmowy zasób, a gracze dostaną klip, gdy coś się dzieje: zabójstwo, napad, pościg. Serwer mówi tylko kiedy. Klip zostaje na komputerze gracza.',
fm1:'Skopiuj folder <code>outsave</code> do <code>resources</code> na serwerze.',
fm2:'Dodaj <code>ensure outsave</code> do <code>server.cfg</code> i zrestartuj serwer.',
fm3:'Gracze raz włączają <b>Ustawienia &gt; Integracje &gt; FiveM</b> w OutSave. Sprawdzą to komendą <code>/outsave</code> na czacie.',
fmK:'Zabójstwa działają od razu. Gracze bez OutSave niczego nie zauważą.',fmG:'Pobierz zasób z GitHuba',fmC:'Z Twoich skryptów',copy:'Kopiuj',
inH:'Gotowe w dwie minuty',
in1:'Pobierz i otwórz <b>OutSave-Setup.exe</b>. Nie prosi o uprawnienia administratora.',
in2:'W <b>Ustawienia &gt; Ogólne</b> kliknij <b>Uruchom test</b>. Po 8 sekundach zobaczysz, czy Twój komputer dobrze nagrywa.',
in3:'Odpal grę i wciśnij <b>F8</b> po dobrej akcji.',
wH:'Windows pokazuje niebieskie ostrzeżenie?',
w1:'OutSave jest nowy i nie ma jeszcze płatnego podpisu, więc Windows go nie zna. Kliknij <b class="k">Więcej informacji</b>, a potem <b class="k">Uruchom mimo to</b>.',
w2:'Rób tak tylko z plikiem z tej strony albo z naszego GitHuba. Przy każdym wydaniu są sumy kontrolne w <a href="https://github.com/Spindeel-dev/OutSave/releases/latest">SHA256SUMS.txt</a>, więc możesz porównać swój plik, a cały kod jest publiczny.',
qH:'Pytania',
q1:'Czy mogę za to dostać bana?',r1:'OutSave nagrywa ekran. Nie dodaje niczego do kodu gry i nie zmienia jej pamięci. W CS2 korzysta z danych, które Valve udostępnia właśnie do tego. Nie ręczymy za każdy anti-cheat, więc jeśli gra zabrania programów do nagrywania, trzymaj się jej zasad.',
q2:'Czy stracę FPS?',r2:'Nagrywanie zawsze coś kosztuje, ale pracę wykonuje osobna część karty graficznej. Jeśli to czujesz, zmniejsz liczbę klatek albo rozdzielczość dla tej gry w ustawieniach.',
q3:'Z jakimi grami działa?',r3:'OutSave nagrywa cały monitor, więc nie ogranicza go żadna lista. Wiele gier rozpoznaje po nazwie, a swoje możesz dodać.',
q4:'Mam ReClip. Co teraz?',r4:'OutSave to nowa nazwa ReClip. Zainstaluj OutSave raz, a klipy i ustawienia zostaną na miejscu. Potem aktualizuje się już sam.',
q5:'Jakie zna języki?',r5:'Polski, angielski, szwedzki, niemiecki i hiszpański.',
q6:'Jak go usunąć?',r6:'Otwórz Ustawienia Windows, wejdź w Aplikacje i odinstaluj OutSave. Klipy zostają.',
q7:'Coś nie działa',r7:'Opisz to na GitHubie i podaj kartę graficzną oraz grę.',r7a:'Zgłoś problem',
eH:'Nie zgub następnej dobrej akcji',src:'Kod źródłowy',rel:'Wszystkie wersje',
legal:'OutSave to wolne oprogramowanie na licencji GPL-3.0. Nazwy gier i firm należą do ich właścicieli, którzy nie mają nic wspólnego z OutSave.'};
const nodes=[...document.querySelectorAll('[data-t]')],EN={};
nodes.forEach(n=>EN[n.dataset.t]=n.innerHTML);
let lang='en';
const setLang=(l,keep)=>{
  lang=l;const d=l==='pl'?PL:EN;
  nodes.forEach(n=>n.innerHTML=d[n.dataset.t]??EN[n.dataset.t]);
  document.querySelectorAll('[data-img]').forEach(i=>i.src=`img/${i.dataset.img}-${l}.webp`);
  document.documentElement.lang=l;
  for(const k of['en','pl'])$('l-'+k).setAttribute('aria-pressed',k===l);
  if(keep)try{localStorage.setItem('lang',l)}catch{}
};
for(const k of['en','pl'])$('l-'+k).addEventListener('click',()=>setLang(k,true));
let saved;try{saved=localStorage.getItem('lang')}catch{}
if(location.hash==='#pl')saved='pl';
if((saved||(navigator.language||'').slice(0,2))==='pl')setLang('pl');

/* ---------- Copy the code ---------- */
let back;$('copy').addEventListener('click',async()=>{const b=$('copy'),pl=lang==='pl';let ok=true;
  try{await navigator.clipboard.writeText($('lua').textContent)}catch{ok=false;const r=document.createRange();r.selectNodeContents($('lua'));getSelection().removeAllRanges();getSelection().addRange(r)}
  b.textContent=ok?(pl?'Skopiowano':'Copied'):(pl?'Zaznaczono, Ctrl+C':'Selected, Ctrl+C');clearTimeout(back);back=setTimeout(()=>b.textContent=lang==='pl'?PL.copy:EN.copy,2200)});
}
