# NiceMailer : remplacer l'interface SwiftUI par une interface Rust ?

Statut : analyse, 22 et 23 décembre 2026. Ce document compare GPUI, GPUI Kit et Rune à l'interface Swift actuelle, avec des mesures. Il contient de quoi reprendre chacune des options plus tard sans refaire l'enquête (section 9).

Il complète `analyse-multiplateforme.md` (6 décembre, l'iPhone d'abord) et le corrige sur trois points : GPUI et Rune savent désormais héberger une vue native, donc une web view ; Rune a plusieurs contributeurs importants ; GPUI a un début de support d'iOS.

## 1. Question posée

L'interface actuelle est en SwiftUI et AppKit. Une interface en Rust apporterait-elle, dans l'ordre :

1. un développement plus rapide, dans un seul langage, avec des tests utilisables par des agents ;
2. une app plus réactive ;
3. accessoirement, Windows, Linux et peut-être iOS ?

Deux points d'attention : des listes extrêmement rapides, et un affichage simple et intégré des mails HTML.

### Cadre retenu

| Sujet | Réponse |
| --- | --- |
| Lenteur constatée | Aucune qui bloque, mais la vitesse est la promesse du produit : la pousser au maximum. |
| Optimisations en Swift | À étudier, mais elles ne servent que macOS. |
| `make ui-test` | Jugé lent : à améliorer. |
| Windows et Linux, ou iPhone | Pas décidé. |
| Interface mobile | Très différente et simplifiée, quel que soit le framework. |

Hypothèses de l'analyse : la web view du système, l'éditeur Tiptap et le contrat JSON-RPC sont conservés ; toutes les données sont générées.

## 2. Réponse courte

**Ne pas migrer maintenant. Remplacer d'abord la liste SwiftUI par une `NSTableView`.**

- Les prototypes Rust sont bien plus rapides que la liste SwiftUI, mais une `NSTableView` récupère déjà l'essentiel du gain : `j` passe de 11,3 à 4,1 ms. **La vitesse seule ne justifie pas une réécriture.**
- **Windows et Linux** peuvent la justifier. Dans ce cas, **GPUI avec GPUI Kit** est le meilleur candidat, à condition que la web view et Tiptap passent l'essai de la section 9.2, qui n'a **pas été fait**.
- **Pour l'iPhone**, SwiftUI reste le meilleur choix : l'interface sera à concevoir de toute façon.
- **Rune** est rapide et très bien outillé, mais trop instable pour en dépendre aujourd'hui.
- Rendre le noyau portable (`analyse-noyau-multiplateforme.md`) sert toutes les options : c'est le seul chantier à engager avant d'avoir choisi.

## 3. Ce qu'il faudrait remplacer

| Élément | Taille ou nature | Conséquence |
| --- | --- | --- |
| App Swift | ~51 000 lignes, 101 fichiers | Une réécriture complète, pas un portage. |
| Éditeur Tiptap | 1 707 lignes de TypeScript, dans une `WKWebView` | Conservé, si le framework héberge une web view avec un focus correct. |
| Lecteur HTML | Une page `WKWebView` par conversation, une racine d'ombre (*shadow root*) par message, CSP stricte, liste de règles de contenu | À reproduire avec WebView2 et WebKitGTK ; leurs filtres de requêtes diffèrent. |
| Tests d'interface | 129 scénarios `.uiscript` (9 681 lignes) | Le langage des scénarios est réutilisable, pas leur lanceur (`UIScript.swift`). |
| Propre à macOS | Sparkle, Quick Look, Contacts, `SMAppService`, notifications | Un équivalent par système. |
| Noyau | Keychain, launchd, signature, chemins `~/Library` | Même travail pour toutes les options. |

Le contrat JSON-RPC (~100 méthodes) limite les dégâts : aucune logique métier n'est dans l'interface.

## 4. Mesures

### 4.1 Conditions

- Mac M1 Max, 10 cœurs, 32 Go. Budget : **8,3 ms par touche** (120 Hz).
- Swift : l'app entière compilée en release, hors écran, 1 500 conversations générées. Temps du thread principal, de la touche à la mise en page, au dessin et au *commit* Core Animation. 100 pressions de `j`, 40 de `ctrl-d`, deux tours.
- GPUI et Rune : une liste et un lecteur de texte fictifs, sans fenêtre. Temps CPU de la mise en page et de la scène, **sans envoi au GPU**. 300 pressions de `j`, 40 de `ctrl-d`, deux tours.

### 4.2 Latence d'une touche (médiane, en ms)

| | `j`, avec lecteur | `ctrl-d`, avec lecteur | `j`, liste seule | `ctrl-d`, liste seule |
| --- | --- | --- | --- | --- |
| Liste SwiftUI actuelle | 11,3 | 46 à 48 | 18 à 19 | 43 |
| Sans `uiTarget` par ligne | 10,5 à 10,9 | 44 | 18 à 20 | 42 à 44 |
| `NSTableView`, lignes dessinées | **4,1 à 4,2** | **9,9 à 10,0** | 7,4 à 9 | 19 à 21 |
| Rune | 1,3 à 1,4 | 4,7 | 0,9 | 2,8 |
| GPUI | 0,8 | 1,2 | 0,7 | 1,2 |

95e centile avec le lecteur, pour `j` puis `ctrl-d` : SwiftUI 12,1 à 12,4 et 49,5 à 51,6 ; `NSTableView` 4,6 à 5,2 et 12,3 à 12,4.

Avec 100 000 lignes, GPUI ne change pas ; Rune passe à 2,0 (`j`) et 5,5 (`ctrl-d`).

### 4.3 Ce que ces mesures disent

- Le coût de la liste SwiftUI **ne dépend pas du nombre de conversations chargées** : environ 8,1 ms par `j` à 120, 600 et 1 500 lignes dans une série antérieure. L'hypothèse inverse, faite au départ, est réfutée.
- Un profil de `ctrl-d` attribue environ 40 % du temps à `ScrollViewProxy.scrollTo` et à la mise en page paresseuse.

### 4.4 Ce qu'elles ne disent pas

- **Swift et Rust ne sont pas directement comparables.** Les prototypes Rust n'ont ni barre d'outils, ni modèle, ni appel au noyau, ni affichage à l'écran. Leurs chiffres sont un plancher, pas une promesse.
- La variante `NSTableView` n'avait ni la colonne du dossier ni les vraies icônes : son gain est un peu surestimé.
- L'image de GPUI a été vérifiée à l'œil. Pour Rune, seuls le déplacement du curseur et le nombre d'éléments dessinés l'ont été.
- **Non testés** : web view et Tiptap dans GPUI ou Rune, menus par-dessus la web view, temps d'affichage d'un mail HTML, mémoire, images perdues, recompilation incrémentale, Windows, Linux, iOS, composants de GPUI Kit.

### 4.5 Les tests d'interface

- Les 129 scénarios passent en **171 s** à 6 en parallèle, avec 5 échecs. Le parallélisme n'explique que deux d'entre eux : `textsize` et `textsize-config` partageaient un même fichier de préférences. Les trois autres (`files-mouse`, `menu-hover`, `themes-regular`) échouent quand le pointeur du Mac est masqué (écran verrouillé, frappe en cours) : SwiftUI ignore alors le survol, même pour un scénario joué seul.
- **Suite donnée** (branche `perf/native-list`) : ces causes sont corrigées, les 129 scénarios passent en 90 à 100 s. La liste est devenue une `NSTableView` : lecteur ouvert, 1 500 conversations, médianes de `j` 8,5 → 4 ms et de `ctrl-d` 46 → 6,5 ms. L'essentiel du gain attendu d'un changement de framework est donc obtenu sans quitter Swift.
- Le lanceur dort 60 ms après chaque commande : environ 7 min 30 cumulées pour 7 553 commandes.
- La lenteur vient donc du lanceur, pas de Swift : **ce n'est pas un argument pour migrer**.

## 5. GPUI

Révision étudiée : `zed-industries/gpui` `3a887c8b1ecff68d0783a5383626f877ffda44fb` (22 décembre 2026). Version publiée : 0.3.0 (9 décembre 2026), Apache-2.0, Rust 1.100.0.

**Pour**

- Le plus rapide de nos mesures ; listes virtualisées fournies (`uniform_list`, `list`).
- Éprouvé par l'éditeur Zed, sur macOS, Windows et Linux.
- Contextes de test et rendu sans fenêtre ; accessibilité par AccessKit.
- `NativeView` (publié dans la 0.3.0) compose une vue native **sous** le contenu GPUI : un menu peut donc recouvrir une page. L'exemple `crates/gpui/examples/native_view.rs` utilise une `WKWebView`.

**Contre et risques**

| Risque | Gravité | Ce qui le lèverait |
| --- | --- | --- |
| `NativeView` n'existe que sur macOS : `new` échoue ailleurs | **Forte** : c'est justement hors de macOS que GPUI a un intérêt | Une version pour Windows et Linux, ou `gpui-webview` de GPUI Kit |
| Changements incompatibles fréquents : 47 fichiers dans `release_notes/breaking` après la 0.3.0 | Moyenne | Épingler une version, prévoir du temps par mise à jour |
| iOS expérimental (~3 700 lignes) | Forte pour l'iPhone | Une annonce de support officiel |
| Champs de texte, menus, tableaux à construire | Moyenne | GPUI Kit |
| Rendu non natif sur macOS | Moyenne | Accepté par choix de design |

## 6. GPUI Kit

Révision étudiée : `37946968d359ff9909c0340c250ff882f97efab3` (23 décembre 2026). Version 1.1.0 (21 décembre ; la 1.0.0 date du 14), Apache-2.0, fixée à GPUI `=0.3.0`. Porté par Longbridge, avec un contributeur principal.

Ce n'est pas une alternative à GPUI, mais une couche au-dessus : le choix réel est « GPUI seul » ou « GPUI avec GPUI Kit ».

**Pour**

- Plus de 75 composants : listes, tableaux, palettes, menus, thèmes.
- Un pilote intégré (clic, touche, capture, enregistrement, par `stdin` ou socket ; `docs/DRIVER.md`) : l'équivalent de notre `UIScript`, adapté aux agents.

**Contre et risques**

| Risque | Gravité | Ce qui le lèverait |
| --- | --- | --- |
| `gpui-webview` (Wry 0.57.3) expérimental | **Forte** | L'essai de la section 9.2 |
| Windows : la page recouvre les menus | Forte : palette et menus passent sur le lecteur | Une composition différente |
| Linux : X11 ou XWayland seulement | Forte pour Linux | Un support natif de Wayland |
| macOS et Linux : dessiner sur la page demande `gpui-fast`, un *fork* de GPUI tenu par Longbridge | Moyenne : dépendance à un second GPUI | La fusion dans GPUI |
| Dépend beaucoup d'une entreprise et d'une personne | Moyenne | — |
| Mobile hors des cibles principales | Forte pour l'iPhone | — |

## 7. Rune

Révision étudiée : `anomalyco/rune` `5d347d4cf4ee51a06cf1b8fff63cc2cf33dfb076` (23 décembre 2026). Créé le 22 octobre 2026, MIT, **aucune version stable**.

**Pour**

- Le support d'iOS le plus avancé des trois (`IOS.md`).
- Les outils sans fenêtre les plus complets : image PNG, arbre d'éléments, entrées scriptées ; rechargement à chaud.
- `native_view` et `native_view_under` hébergent des vues macOS, iOS, Windows et X11.
- Rapide, un peu moins que GPUI ici.

**Contre et risques**

| Risque | Gravité | Ce qui le lèverait |
| --- | --- | --- |
| Pas de version : il faut épingler une révision de `dev` | **Forte** | Une version stable et une politique de compatibilité |
| Rythme extrême : 100 commits en 6 heures le jour de l'étude, 3 789 notes de changement non publiées, ~3 700 issues | **Forte** : chaque mise à jour est une migration | Un ralentissement constaté sur plusieurs mois |
| Aucune *pull request* acceptée | Forte : un bug bloquant impose un *fork* | Un changement de règle |
| Web view à fournir soi-même ; la crate intégrée est refusée (#9308) | Forte | Une crate tierce solide |
| WebKitGTK non pris en charge sous Wayland | Forte pour Linux | — |

## 8. Comparaison

| Critère | Swift avec `NSTableView` | GPUI et GPUI Kit | Rune |
| --- | --- | --- | --- |
| Facilité de développement | Deux langages, 51 000 lignes acquises | Un langage, tout à réécrire | Un langage, tout à réécrire, API mouvante |
| Vitesse de la liste | Bonne, `ctrl-d` à 10 ms avant optimisation | Excellente (plancher mesuré) | Très bonne (plancher mesuré) |
| Mails HTML et Tiptap | Acquis | macOS plausible, reste incertain | À construire |
| Windows et Linux | Non | Oui, web view à prouver | Oui, web view à construire |
| iPhone | Réutilisation partielle | Expérimental | Avancé, instable |
| Tests par agents | `.uiscript`, à accélérer | Pilote intégré | Le plus complet |
| Intégration à macOS | Complète | À refaire | À refaire |
| Risque | Faible | Moyen à élevé | Élevé |

### Windows et Linux, ou iPhone ?

Ce sont deux paris séparés, et aucun framework ne les gagne ensemble aujourd'hui.

- **iPhone d'abord** : garder Swift, partager un package entre Mac et iPhone. Une interface Rust sur le Mac n'aide pas.
- **Windows et Linux d'abord** : GPUI et GPUI Kit, en gardant l'app Swift sur macOS jusqu'à la parité. La nouvelle interface se branche sur le même noyau, donc les deux peuvent coexister.
- **Pas décidé** : rendre le noyau portable, puis rouvrir ce document.

## 9. Reprendre une option

### 9.1 Refaire les mesures

Les prototypes sont conservés sous forme de correctifs dans `analyse-interface-rust/`. À appliquer sur les révisions exactes citées plus haut :

```sh
# GPUI. `runtime_shaders` avoids needing Xcode's offline Metal compiler.
git clone https://github.com/zed-industries/gpui && cd gpui
git checkout 3a887c8b1ecff68d0783a5383626f877ffda44fb
git apply <niceMailer>/specifications/analyse-interface-rust/gpui-nm-bench.patch
RUSTUP_TOOLCHAIN=1.100.0 cargo build --release -p gpui_visual_tests \
  --features test-support,gpui_platform/runtime_shaders --bin nm_bench
target/release/nm_bench <directory for the images>

# Rune.
git clone https://github.com/anomalyco/rune && cd rune
git checkout 5d347d4cf4ee51a06cf1b8fff63cc2cf33dfb076
git apply <niceMailer>/specifications/analyse-interface-rust/rune-nm-bench.patch
RUSTUP_TOOLCHAIN=1.99.0 cargo build --release -p nm-bench
target/release/nm-bench
```

Entrer dans le dossier de GPUI suffit pour que `rustup` installe Rust 1.100.0.

### 9.2 GPUI et GPUI Kit : l'essai décisif

Construire une seule tranche verticale, sur macOS, branchée au vrai noyau avec des données générées :

1. la liste, avec `uniform_list` et le modèle de `gpui-nm-bench.patch` ;
2. un mail HTML dans une web view, avec la CSP et le blocage des images distantes ;
3. Tiptap dans une seconde web view ;
4. la palette de commandes ouverte **par-dessus** la web view ;
5. le trajet du focus : liste, lecteur, éditeur, retour par `esc`.

Comparer les deux voies : `NativeView` de GPUI, et `gpui-webview` avec `gpui-fast`.

**Continuer si** : aucune touche perdue entre les web views et GPUI, la palette recouvre la page sans clignoter, `j` reste sous 8,3 ms à l'écran, saisie avec touches mortes et IME correcte dans Tiptap. **Arrêter si** l'un de ces points demande de modifier GPUI.

Refaire ensuite les étapes 2 à 5 sur Windows, puis sur Linux avec Wayland : c'est là que se trouve le risque. Ne commencer la réécriture qu'après.

Cet essai ouvre une vraie fenêtre, qui prend le clavier : prévenir la personne qui utilise le Mac.

### 9.3 Rune : quand rouvrir le dossier

Rouvrir quand ces trois conditions sont réunies : une version stable publiée, une politique de compatibilité tenue pendant trois mois, et une web view fonctionnelle sous Windows et Wayland. Suivre alors le même essai qu'en 9.2, avec `native_view_under`.

### 9.4 Rester en Swift : la suite immédiate

1. Rendre `make ui-test` parallèle et réduire ses attentes fixes.
2. Remplacer la liste par une `NSTableView`, lignes dessinées en AppKit, rendu identique.
3. Mesurer à nouveau ; objectif : 95 % des touches sous 8,3 ms, `ctrl-d` compris, lecteur ouvert.
4. Mesurer les autres listes (fichiers, expéditeurs) et n'y toucher que si le gain est réel.

### 9.5 iPhone

Suivre `analyse-multiplateforme.md`, sections 6 et 7, et `analyse-noyau-multiplateforme.md`, section 8.

## 10. Ce qui ferait changer d'avis

- **Vers GPUI** : la décision de viser Windows ou Linux, et l'essai 9.2 réussi sur ce système.
- **Vers Rune** : les conditions de la section 9.3, et l'iPhone comme priorité avec une seule interface partout.
- **Contre Swift** : une liste `NSTableView` qui resterait au-dessus de 8,3 ms à cause de SwiftUI autour d'elle, une fois optimisée.

## 11. Sources

Consultées les 22 et 23 décembre 2026 : dépôts et notes de version de [GPUI](https://github.com/zed-industries/gpui) et [Rune](https://github.com/anomalyco/rune), [gpui.rs](https://gpui.rs), [gpui-kit.com](https://gpui-kit.com). Les étoiles et nombres de commits changent vite : les revérifier avant toute décision.
