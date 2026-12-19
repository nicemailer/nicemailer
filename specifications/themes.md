# NiceMailer : thèmes

Statut : à valider (22 novembre 2026 ; éditeur de thèmes, section 12, ajouté le 9 décembre 2026). Complète `ui.md` (« Un thème est une présentation »), `configuration.md` (un dossier de fichiers de configuration de plus) et `raccourcis.md`, dont il reprend les règles de lecture.

## 1. Objet

Ce document spécifie comment un thème de l'app Swift est entièrement décrit par un fichier : le dossier `themes/`, le format des fichiers, l'héritage entre thèmes, le catalogue de ce qu'un thème peut régler, et la façon dont le noyau les lit et dont l'app s'en sert. Les quatre thèmes livrés, geek, clean, regular et minimal, sont décrits de cette façon ; ils ne se modifient pas, mais un utilisateur peut créer autant de thèmes qu'il veut à partir d'eux, dans l'éditeur des Préférences (section 12) ou par un fichier.

## 2. Principes

- **Un thème est une feuille de style.** Il règle la présentation : couleurs, polices, proportions, arrondis, animations, et choisit parmi des variantes que l'app sait dessiner (barre de statut ou barre d'outils, blocs montrés, avatars…), dont l'affichage des mails reçus, en texte ou en HTML (section 6.6). Il ne décrit pas une disposition libre : chaque variante est du code de l'app, écrit et testé. Le catalogue (section 6) s'enrichit avec l'app ; un fichier ne peut rien demander qui n'y figure pas.
- **Un thème ne retire aucune fonction.** Il peut masquer un bloc de la barre ou de la barre d'outils, jamais une fonction : la touche du bloc masqué marche toujours, son menu s'ouvre comme d'habitude. Désactiver une fonction reste un réglage de `config.toml` (`ai.enabled`, par exemple).
- **Un thème ne contient que des données.** Pas de code, pas d'expression, pas d'image ni de police à charger, rien qui désigne une adresse distante ou un fichier. Un thème reçu de quelqu'un peut donc être posé dans le dossier sans risque. Embarquer une police ou une image dans un thème pourra venir plus tard ; ce n'est pas prévu dans cette version.
- **La taille du texte n'appartient pas au thème.** Elle dépend des yeux de la personne : elle reste dans `config.toml` (`ui.text_size`, `ui.status_bar_text_size`) et ⌘+ ⌘− ⌘0 la changent comme aujourd'hui. Le thème ne donne que des proportions (section 5.3).
- **Un thème ne change pas ce qui part.** Il règle la lecture, jamais la rédaction : le format d'un nouveau mail reste `compose.format` dans `config.toml` (`edition.md`, section 3). Changer de thème pour son apparence ne doit pas changer le MIME envoyé aux destinataires, et un thème reçu de quelqu'un ne doit rien décider de ce qu'on envoie.
- **Mêmes touches pour tous les thèmes.** Le clavier ne dépend pas du thème (`raccourcis.md`) ; un thème choisit seulement si les blocs rappellent leur touche.
- **Le noyau lit les fichiers.** Comme `config.toml` et `keymap.toml`, c'est le noyau qui lit, valide, résout l'héritage et surveille les fichiers ; l'app reçoit le thème résolu par le contrat (section 8). L'app ne fait que deux choses que le noyau ne peut pas faire : traduire une couleur du système et vérifier qu'une police est installée sur le Mac (section 7).
- **Les thèmes livrés sont des modèles.** Ils ne se modifient ni dans l'app ni par un fichier : un thème de l'utilisateur part de l'un d'eux (`extends`) et ne contient que ses différences (section 4).
- **Un éditeur dans les Préférences, des fichiers pour l'utilisateur avancé.** Le thème se choisit au clavier (`v` `t`, section 9), dans l'onglet Apparence des Préférences ou dans `config.toml`. Il se modifie dans l'onglet Apparence (section 12), où chaque type de valeur a son contrôle, ou en éditant son fichier ; les deux voies écrivent le même fichier et chacune voit aussitôt ce que l'autre a changé. C'est le noyau qui écrit le fichier pour l'éditeur (section 12.9), en gardant les commentaires et l'ordre de ce que l'utilisateur a écrit à la main.

## 3. Emplacement, création, lecture

- Les thèmes sont dans **`themes/`, dans le dossier de `config.toml`** (`~/.config/nicemailer/themes/`, ou à côté du fichier désigné par `NICEMAILER_CONFIG`). Un thème est un fichier `<nom>.toml` ; son nom est celui du fichier, en minuscules, chiffres et tirets (`mon-theme`). Un fichier dont le nom ne suit pas cette règle est ignoré avec un avertissement.
- **Thèmes livrés.** `geek`, `clean`, `regular` et `minimal` (ajouté en novembre 2026, section 6.7) sont embarqués dans le noyau : ils existent même sans fichier.
- **Création au démarrage.** Le dossier `themes/` est créé s'il manque ; il ne contient plus de fichier des thèmes livrés (décembre 2026 : avant, `geek.toml`, `clean.toml`, `regular.toml` et `minimal.toml` y étaient créés commentés, et les modifiaient une fois décommentés). `nicemailer theme defaults <nom>` donne toujours le fichier complet et commenté d'un thème livré, pour lire ce qu'il règle.
- **Fichier d'un thème créé.** Un thème créé par l'éditeur ou par `nicemailer theme new` suit les règles de `configuration.md`, section 3 : les en-têtes de tables ne sont pas commentés, chaque clé est écrite commentée avec la valeur du parent et son rôle (`# unread = "system.accent"   # point des mails non lus`). Il suffit d'enlever le `# `. Une clé laissée commentée suit le parent, même quand il change.
- **Nom réservé.** Un fichier qui porte le nom d'un thème livré (`clean.toml`) est refusé (« nom réservé à un thème livré : renommez le fichier »), sauf au démarrage, où il est migré (section 12.11).
- **Lecture** : au démarrage, puis à chaque changement du dossier (FSEvents), sans redémarrage. Les événements d'un enregistrement sont groupés comme pour `config.toml`.
- **Indépendant des autres fichiers.** Un thème invalide ne fait refuser ni `config.toml`, ni `accounts.toml`, ni `keymap.toml`, ni les autres thèmes. Une faute de couleur ne doit pas désactiver les comptes.
- **Fichier invalide : refusé en entier.** Le noyau garde la version précédente de ce thème. Au démarrage, sans version précédente : le thème, dont on ne sait plus ce qu'il étend, laisse la place au thème par défaut, avec un avertissement, et le noyau émet `ConfigError {file: "themes/sepia.toml", line, key, message}`. L'app l'affiche en rouge dans la barre de statut (ou le sous-titre de la barre d'outils), avec la ligne, jusqu'à ce que le fichier soit corrigé. Sont invalides :
  - une syntaxe TOML incorrecte ;
  - une table inconnue ;
  - une valeur du mauvais type, hors de ses bornes ou absente de ses choix (section 6) ;
  - une couleur mal écrite ou un nom de couleur du système inconnu (section 5.1) ;
  - un `extends` vers un thème qui n'existe pas, ou un héritage circulaire, ou plus de 8 niveaux ;
  - dans `blocks`, un bloc inconnu ou cité deux fois ;
  - un nom de fichier réservé à un thème livré, hors de la migration du démarrage (section 12.11) ;
  - un `name` (le nom affiché, section 12.3) vide, de plus de 40 caractères, ou déjà porté par un autre thème du dossier ou par un thème livré.
- **Clé inconnue : avertissement**, pas erreur. La ligne est ignorée et `nicemailer theme check` la signale. Un thème écrit pour une version plus récente de NiceMailer reste lisible par une plus ancienne.
- **Version du format** : `version = 1`.
- **Taille** : un fichier de plus de 64 Ko est refusé (un thème en fait quelques-uns ; la borne protège le noyau d'un fichier qui n'en est pas un).

## 4. Héritage

- Chaque thème a un parent, dont il reprend toutes les valeurs ; le fichier ne contient que les différences.
- **Les thèmes livrés ne se modifient pas** (décembre 2026). Avant, un fichier qui portait le nom d'un thème livré le modifiait (origine `builtin_modified`) ; un tel fichier est désormais migré au démarrage en un thème de l'utilisateur (section 12.11).
- **Chaque fichier déclare son parent** : `extends = "clean"`, un thème livré ou un autre thème du dossier. Sans `extends`, le parent est le thème par défaut, avec un avertissement.
- Le parent est résolu tel qu'il est : un thème qui étend un autre thème du dossier suit ce que l'utilisateur y change.
- Le parent d'un thème ne change pas dans l'éditeur (section 12.4) ; on peut toujours changer `extends` à la main dans le fichier.
- Un thème dont le parent est refusé se résout sur la dernière version valide de ce parent.
- L'héritage se fait clé par clé. Une table (`[colors]`) n'est pas remplacée en bloc : seules les clés écrites changent. Seule exception, `blocks` (section 6.1), une liste, qui se remplace en entier.

## 5. Valeurs

### 5.1 Couleurs

Une couleur s'écrit de trois façons :

- **`"#RRGGBB"`** ou **`"#RRGGBBAA"`** : la même couleur dans les deux apparences ;
- **`{ light = "#FAFAF8", dark = "#1B1D23" }`** : une couleur par apparence de macOS ; les deux sont obligatoires ;
- **`"system.<nom>"`** : une couleur du système, que macOS adapte lui-même à l'apparence, au contraste augmenté et à la couleur d'accent choisie dans Réglages Système. Noms acceptés : `accent`, `label`, `secondary_label`, `tertiary_label`, `separator`, `window_background`, `control_background`, `under_page_background`, `text_background`, `selected_content_background`, `unemphasized_selected_content_background`, `alternating_content_background`, `find_highlight`, `red`, `orange`, `yellow`, `green`, `blue`, `purple`, `gray`.

Le noyau vérifie l'écriture ; l'app traduit les noms du système (section 7).

### 5.2 Polices

Une police s'écrit :

- **`"system"`** (SF Pro), **`"system-mono"`** (SF Mono), **`"system-serif"`** (New York), **`"system-rounded"`** (SF Pro Rounded) ;
- ou **le nom d'une famille** : `"iA Writer Mono V"` (livrée avec l'app), `"Iosevka"`, `"Charter"`. La famille doit être installée sur le Mac ou livrée avec l'app ; sinon l'app prend `"system"` (ou `"system-mono"` si la clé exige une chasse fixe, ce qu'aucune n'exige aujourd'hui) et le signale (section 7).

### 5.3 Proportions

La taille du texte vient de `config.toml`. Le thème donne :

- des **facteurs** de taille de texte (`reading_scale = 1.08` : le corps des mails 8 % plus grand que l'interface) ;
- des **longueurs en points, écrites pour un texte de 12 pt** (hauteur de ligne, arrondis, marges), que l'app multiplie par `ui.text_size / 12`, exactement comme les longueurs de geek aujourd'hui (`TextSize.referenceSize`). Un thème garde ainsi ses proportions à toutes les tailles.
- Les **durées** sont en millisecondes et ne dépendent pas de la taille. L'app les met à 0 quand Réglages Système demande de réduire les animations.

## 6. Catalogue

Chaque clé a son type, ses bornes ou ses choix, et sa valeur dans les thèmes livrés geek, clean et regular ; minimal reprend celles de clean, sauf les clés de la section 6.7. Les valeurs ci-dessous sont celles des maquettes validées en novembre 2026 ; les fichiers embarqués font foi, et un test vérifie qu'ils reprennent cette section.

### 6.1 `[window]` : la fenêtre et sa commande

| Clé | Choix | geek | clean | regular | Rôle |
| --- | --- | --- | --- | --- | --- |
| `bar_type` | `status_bar`, `toolbar` | `status_bar` | `status_bar` | `toolbar` | Commande de la fenêtre : barre de statut compacte, ou barre d'outils macOS dont chaque bouton est un bloc |
| `title_bar` | `shown`, `hidden`, `merged` | `merged` | `merged` | `merged` | `hidden` : ni barre de titre ni boutons (le contenu monte jusqu'en haut, comme `ui.title_bar = "hidden"` aujourd'hui). `merged` : pas de barre de titre, les boutons rouge, jaune, vert sont dans la barre de statut ou la barre d'outils |
| `key_hints` | booléen | `true` | `false` | `false` | Les blocs rappellent leur touche (`@`, `;`…) ; les touches marchent dans tous les cas. Valeur de départ : une fois que l'utilisateur a choisi avec `v` `?` (Afficher les touches, Masquer les touches ; décembre 2026), son choix vaut pour tous les thèmes (`raccourcis.md`, `menu.view`) |
| `block_labels` | booléen | `false` | `true` | `true` | Les blocs d'action disent leur nom (Afficher, Déplacer, Enregistrer, IA…) à côté de leur icône |
| `bar_height` | 14 à 48 | 20 | 40 | 44 | Hauteur de la barre de statut (ou de la barre d'outils), en points pour un texte de barre de 12 pt |
| `bar_size` | `small`, `medium`, `large` | `medium` | `medium` | `medium` | Taille des icônes et des textes de la barre de statut ou de la barre d'outils, comme dans une app Mac : petite (× 0,85), moyenne (× 1), grande (× 1,2) ; la hauteur de la barre et l'espace dans ses blocs suivent. C'est une proportion, pas une taille : elle s'applique à `ui.status_bar_text_size` et à ⌘+ ⌘− (section 5.3) |
| `block_style` | `plain`, `pill` | `plain` | `pill` | `pill` | `pill` : chaque bloc dans une pilule, le compte et le dossier en gras, les actions en gris, le bloc dont le menu est ouvert surligné, comme un onglet de site |
| `bar_line` | booléen | `false` | `true` | `true` | Un filet entre la barre et les mails |
| `blocks` | liste | voir dessous | | | Blocs montrés, dans l'ordre |
| `default_columns` | 1, 2, 3 | 2 | 2 | 3 | Nombre de colonnes d'une première fenêtre |
| `list_layout` | `columns`, `stacked` | `columns` | `stacked` | `stacked` | Présentation de la liste des mails tant que l'utilisateur n'a pas choisi avec `v` `l` (`ui.md`, « Liste ») : une ligne par mail en colonnes, ou trois lignes (expéditeur et date, sujet, extrait) ; ajouté en novembre 2026 |

`blocks` liste les blocs de la barre de statut ou de la barre d'outils : `account`, `folder`, `attributes`, `view`, `move`, `save`, `ai`, `help`, et deux séparateurs, `"|"` (un large espace) et `"->"` (tout l'espace restant : ce qui suit va à droite). Un bloc absent est masqué, pas désactivé (section 2). Valeur des trois thèmes livrés : `["account", "folder", "attributes", "|", "view", "|", "move", "save", "ai", "->", "help"]`. Le bloc du mode (l'icône de l'application, ou `EDT`, `PCK`, `ASK`), héritage de Helix, a été retiré en novembre 2026. Trois éléments ne sont pas des blocs et ne peuvent pas être masqués, car ils disent ce que l'app fait : les messages (résultat d'une action, erreur, fichier de configuration refusé), l'avancement de la synchronisation et la question en attente. Avec la barre de statut, ils restent à son extrémité droite ; avec la barre d'outils de regular (décembre 2026), le sélecteur du menu `;` occupe à gauche une largeur constante (adaptée au titre le plus long du menu `;`, et cliquable avec chevron vers le bas aussi bien sur les dossiers que sur Contacts, Tags, Groupes, Fichiers et Historique), suivi de `account`, `attributes` et `view` (qui ne bougent ainsi jamais d'un panneau à l'autre, les pastilles de filtre venant après `view`), les messages et l'avancement occupent l'espace central, et les actions (`move`, `save`, `ai` — ou en Quarantaine un bouton icône + nom par cible de tri, suivi de `ai`) ainsi que `help` sont à droite ; chaque élément cliquable réagit au survol et au menu ouvert, et en fenêtre étroite les boutons passent en icône seule (jamais de texte tronqué à côté d'une icône). Dans les barres assez hautes pour deux lignes (`regular` et `clean`, `bar_height >= 36`), un message composé long passe sur deux lignes à une frontière ` · ` (par exemple avant « les prochains mails… »), et deux informations simultanées (comme un message d'action et un compteur de mails marqués) s'empilent sur deux lignes pour rester lisibles et laisser plus de largeur aux boutons. En revanche, un message de retour d'action (déplacement, envoi, annulation…) prend temporairement la place du message persistant d'avancement d'un import initial, qui revient aussitôt le message disparu.

### 6.2 `[fonts]`

| Clé | Type | geek | clean | regular | Rôle |
| --- | --- | --- | --- | --- | --- |
| `interface` | police | `"iA Writer Mono V"` | `"system"` | `"system"` | Toute l'interface : liste, barres, menus, sélecteurs |
| `reading` | police | `"iA Writer Mono V"` | `"system"` | `"system"` | Corps des mails en texte, et police par défaut du HTML assaini qui n'en donne pas |
| `reading_scale` | 0,75 à 1,5 | 1,0 | 1,15 | 1,08 | Taille du corps des mails par rapport à `ui.text_size` |
| `reading_line_spacing` | 0 à 16 | 3 | 6 | 4 | Points ajoutés entre deux lignes du corps des mails, quelle que soit la taille du texte (geek : les 3 points de son lecteur) |
| `title_scale` | 0,75 à 2,0 | 1,0 | 1,7 | 1,3 | Taille du sujet en tête du lecteur |

Le texte de la barre de statut garde sa taille propre (`ui.status_bar_text_size`).

### 6.3 `[layout]`

Longueurs en points pour un texte de 12 pt (section 5.3).

| Clé | Type | geek | clean | regular | Rôle |
| --- | --- | --- | --- | --- | --- |
| `row_height` | 14 à 48 | 20 | 30 | 24 | Hauteur d'une ligne de la liste |
| `row_radius` | 0 à 16 | 0 | 8 | 6 | Arrondi de la ligne choisie ; les boutons de la ligne du sujet du lecteur (`text` / `html` / `images`, désabonnement) sont arrondis dans la même proportion, ramenée à leur hauteur |
| `row_inset` | 0 à 16 | 0 | 8 | 8 | Retrait de la ligne choisie par rapport aux bords de la liste |
| `zebra` | booléen | `false` | `false` | `true` | Lignes alternées |
| `menu_row_height` | 0, ou 14 à 40 | 0 | 26 | 22 | Hauteur d'une ligne des menus et sélecteurs ; 0 : la hauteur de son texte (geek) |
| `popup_radius` | 0 à 24 | 0 | 14 | 9 | Arrondi des menus, sélecteurs, questions et panneaux |
| `popup_shadow` | booléen | `false` | `true` | `true` | Ombre portée sous ces panneaux |
| `popup_padding` | 4 à 32 | 10 | 18 | 12 | Marge intérieure des menus, sélecteurs et panneaux, autour de leur titre et de leurs lignes |
| `menu_keys` | `left`, `right` | `left` | `right` | `right` | Place de la touche sur une ligne de menu ; à droite, le nombre de mails non lus d'un dossier est dans une petite pastille teintée de la couleur des non lus, écartée de la touche, pour ne pas se lire avec elle |
| `message_cards` | booléen | `false` | `false` | `true` | Chaque message de la conversation dans un cadre arrondi, en texte comme en HTML ; un mail seul aussi. Un mail plus large que la colonne élargit son cadre |
| `avatars` | booléen | `false` | `false` | `true` | Initiales de l'expéditeur devant chaque message, dans une pastille grise, tirées de son nom, à défaut de son adresse (rien n'est chargé) |
| `attachments` | `tiles`, `rows` | `tiles` | `rows` | `rows` | Pièces jointes d'un message : `tiles`, des pavés de 3 à 5 par ligne, une icône symbolique dans les couleurs du thème, le nom coupé au milieu et la taille ; `rows`, une ligne par fichier, l'icône de macOS pour son type (celle du Finder), le nom complet, jamais coupé (il passe à la ligne s'il le faut), puis la taille. Même rôle dans les deux : un clic enregistre, ⌘-clic enregistre et ouvre (ajouté en novembre 2026) |
| `reader_max_width` | 0, ou 320 à 1200 | 0 | 560 | 0 | Largeur maximale de la colonne du lecteur, centrée, en texte comme en HTML ; le titre (sujet et contrôles) est dans la même colonne : le sujet commence où commence le texte, les contrôles finissent où il finit. Une adresse longue est coupée au bord de la colonne. Une lettre qui contient un élément plus large (une signature) garde son texte dans la colonne, sous le sujet : son cadre s'élargit vers la droite. Un autre mail HTML intrinsèquement plus large que la colonne élargit son cadre (centré) dans la largeur disponible du panneau, puis se réduit à l'échelle si le panneau lui-même reste trop étroit, afin d'éviter toute barre de défilement horizontale ; 0 : toute la largeur, moins 12 pt de chaque côté |
| `reader_title_padding` | 0 à 32 | 0 | 12 | 0 | Marge au-dessus et au-dessous du sujet du lecteur, jamais sur ses côtés : le titre reste aligné sur la colonne du texte (`reader_max_width`) ; sa moitié sépare les deux lignes du titre quand il en prend deux ; 0 : aucune (la ligne sous le titre le sépare déjà) |
| `scrollers` | `none`, `thin`, `standard` | `none` | `thin` | `standard` | Ascenseurs |
| `separators` | `lines`, `space` | `lines` | `space` | `lines` | Zones séparées par des traits, ou surtout par du blanc. Avec `message_cards`, pas de trait sous le titre du lecteur : le bord de la première carte en tient lieu |

### 6.4 `[motion]`

| Clé | Type | geek | clean | regular | Rôle |
| --- | --- | --- | --- | --- | --- |
| `sidebar_ms` | 0 à 600 | 0 | 120 | 260 | Apparition de la colonne des dossiers |
| `popup_ms` | 0 à 300 | 0 | 80 | 0 | Apparition des menus et sélecteurs (les menus de macOS n'en ont pas) |

### 6.5 `[colors]`

| Clé | Rôle | geek (clair / sombre) | clean | regular |
| --- | --- | --- | --- | --- |
| `background` | Fond de la fenêtre et du lecteur | `#FAFAF8` / `#1B1D23` | `#FFFFFF` / `#1B1D1F` | `system.text_background` |
| `sidebar` | Colonne des dossiers | = `background` | `#F6F6F3` / `#1E2022` | `system.window_background` |
| `list` | Liste des mails | = `background` | `#FFFFFF` / `#18191B` | `system.text_background` |
| `bar` | Barre de statut ou barre d'outils | `#EDEDEA` / `#24262E` | `#FFFFFF` / `#18191B` | `system.window_background` |
| `text` | Texte de l'interface | `#24262B` / `#C3C6C1` | `#1C1E1B` / `#E6E7E3` | `system.label` |
| `reading_text` | Corps des mails, lus et rédigés. Suit `text` tant que le thème ne le donne pas : un thème qui ne change que `text` change les deux. Ajouté en décembre 2026 | = `text` | = `text` | = `text` |
| `muted` | Texte secondaire (dates, compteurs, en-têtes) | `#6B6E75` / `#868B97` (assombri en novembre 2026 : 3,3:1 et 3,6:1 avant, sous WCAG AA) | `#676C65` / `#92978F` | `system.secondary_label` |
| `accent` | Ce qui n'est pas du texte (un cadre) | `#8AA581` | `#8AA581` | `system.accent` |
| `accent_text` | Touches des menus, tags, curseur | `#56704E` / `#8AA581` | `#4E6A46` / `#9DBB93` | `system.accent` |
| `selection` | Ligne choisie | `#D3E0CE` / `#33432F` | `#EEF2EC` / `#272D26` | `system.selected_content_background` |
| `selection_text` | Texte de la ligne choisie | = `text` | = `text` | `#FFFFFF` |
| `marked` | Lignes marquées (`J` `K`) | `#F3E3EE` / `#3A2E45` | idem geek | idem geek |
| `marked_bar` | Barre des lignes marquées | `#C2408F` / `#E08AC0` | idem | idem |
| `separator` | Traits | `#DDDDD8` / `#30333C` | `#ECECE8` / `#2A2C2F` | `system.separator` |
| `popup` | Menus, sélecteurs, panneaux | `#FFFFFF` / `#262833` | `#FFFFFF` / `#222427` | `system.control_background` |
| `unread` | Point des non lus | `#B07D16` / `#E6C07B` | idem geek | `system.accent` |
| `flag` | Drapeau | `#D9661C` / `#F0883E` | idem geek | `system.orange` |
| `error` | Erreurs | `#C0392B` / `#E06C75` | idem | `system.red` |
| `virtual_folder` | Dossiers virtuels (Work, All Mail, Everything) | = `accent_text` | = `accent_text` | = `accent_text` |

**Mails HTML et rédaction.** Le lecteur HTML et l'éditeur des réponses reçoivent les polices et les couleurs résolues ; Dark Reader reçoit `background` et `reading_text` de l'apparence sombre (`ui.md`, « Thème geek : choix retenus »). Le mail lui-même garde ses couleurs quand il prévoit son mode sombre. Ses fonds « papier » sont transparents, pour laisser voir `background` (`ui.md`, « HTML de l'expéditeur »).

**Contraste.** Pour chaque apparence, le noyau calcule le contraste de `text`, `muted` et `accent_text` sur `background` et `list`, de `reading_text` sur `background`, et de `selection_text` sur `selection`. Sous 4,5:1 (WCAG AA), c'est un **avertissement**, pas un refus : un thème peu lisible reste le choix de son auteur. Les thèmes livrés n'en ont aucun (test). Une couleur du système n'est pas vérifiée : macOS en répond.

### 6.6 `[reader]`

| Clé | Choix | geek | clean | regular | Rôle |
| --- | --- | --- | --- | --- | --- |
| `body_format` | `text`, `html` | `text` | `html` | `html` | Affichage des mails reçus quand rien n'est mémorisé pour leur expéditeur |
| `images` | `on_demand`, `local`, `all` | `on_demand` | `on_demand` | `on_demand` | Images d'un mail reçu qui s'affichent d'elles-mêmes quand rien n'est mémorisé pour son expéditeur : aucune, celles que le mail contient, ou aussi les images distantes. Ajouté en décembre 2026 |
| `html_min_font_size` | 0, ou 6 à 24 | 11 | 11 | 11 | Plus petit texte d'un mail en HTML, en points pour un texte de 12 pt : un texte plus petit (`px`, `pt`, `em`, `<font size=1>`, `<small>`) est dessiné à cette taille ; elle grandit avec la taille du texte (⌘+ ⌘−) comme toute la page ; 0 : aucun minimum. Ajouté en novembre 2026 |
| `transparent_background` | `always`, `dark_only`, `never` | `always` | `always` | `always` | Quand le fond blanc, gris pâle ou crème d'un mail en HTML laisse voir celui du thème : toujours, en apparence sombre seulement, ou jamais. Ajouté en décembre 2026 |
| `title_actions` | liste de noms, voir ci-dessous | `["folder_name", "show_all", "pixels", "unsubscribed", "move_todo", "move_waiting", "move_archive", "\|", "reply_all", "reply_sender", "forward", "unsubscribe", "flag", "text_or_html"]` | idem | idem | Les contrôles de la ligne de titre du lecteur, dans l'ordre d'affichage. Ajouté en novembre 2026 ; déplacements et espace en décembre 2026 |
| `title_button_size` | `small`, `medium`, `large` | `medium` | `medium` | `medium` | Taille des boutons encadrés des lignes de titre, du lecteur et d'une réponse : 85 %, 100 %, 125 %. Ajouté en décembre 2026 |
| `title_button_visibility` | `always`, `dimmed`, `on_hover` | `always` | `always` | `always` | Les boutons de la ligne de titre du lecteur hors survol du titre : toujours affichés, estompés, ou masqués. Ajouté en décembre 2026 |
| `title_text` | `subject`, `private_title` | `subject` | `subject` | `subject` | Le titre qu'une conversation à titre privé montre en grand dans le lecteur : l'objet du mail ou le titre privé. Ajouté en décembre 2026 |

- **`title_actions`** liste les contrôles de la ligne de titre du lecteur (`ui.md`, « Boutons de l'en-tête »), dans l'ordre : d'abord ce qu'elle dit — `folder_name` (le dossier en Everything), `show_all` (le bouton de `T`, rempli quand tout est affiché, `ui.md`), `pixels` (l'œil barré des pixels bloqués), `unsubscribed` (« désabonné le … ») — puis les actions : `reply_all` (`r`), `reply_sender` (`R`), `forward` (`F`), `unsubscribe` (⌘U), `flag` (`I`), `text_or_html` (le sélecteur text | html | images). Un nom omis n'apparaît plus, sa touche marche encore ; un nom inconnu ou en double refuse le fichier. Un contrôle sans objet pour le mail affiché est caché (pas d'offre de désabonnement, pas de partie HTML…), et en Quarantine les trois boutons de réponse et de transfert sont cachés.
- **Les déplacements** (ajouté en décembre 2026) : un nom par dossier du workflow, `move_inbox`, `move_todo`, `move_waiting`, `move_archive`, `move_newsletter`, `move_paperwork`, `move_quarantine`, `move_deleted`, `move_junk`, `move_banned`, chacun configuré à part. Le bouton est l'icône du dossier (celle de la colonne des dossiers et de la barre de tri de la Quarantine), l'infobulle donne le nom du dossier et les touches qui font la même chose : `m` puis la touche du dossier (« Déplacer vers Todo (m t) »), une seule touche en Quarantine, et pas de parenthèses si aucune touche ne fait ce déplacement. Un clic fait ce que fait `m` suivi de la touche du dossier : les mails marqués, sinon le mail affiché, avec la même annulation par `z`. Le bouton n'apparaît que si le dossier du mail permet ce déplacement (`move_targets`, `dossiers.md`), Quarantine comprise ; jamais sur l'écran Fichiers, dont le lecteur montre un mail pour son fichier. Les quatre thèmes fournis montrent Todo, Waiting et Archive, avant les réponses.
- **L'espace `|`** (ajouté en décembre 2026), comme dans la barre (section 6.1) : un écart entre deux groupes, autant de fois qu'on veut. Il n'est gardé qu'entre deux contrôles montrés : à un bout, à côté d'un autre espace ou du ressort une fois les contrôles sans objet cachés, il ne séparerait rien.
- **Le ressort `->`** (ajouté en décembre 2026), comme dans la barre, mais une seule fois (un second refuse le fichier) : ce qui vient avant lui suit le sujet, ce qui vient après va au bout droit de la ligne (sur deux lignes : au début et au bout de la ligne des contrôles). Sans lui, toute la rangée est calée à droite. Il sert surtout avec des boutons estompés ou masqués : `["folder_name", "->", "move_todo", …]` garde le nom du dossier contre le sujet au lieu de le laisser flotter au milieu de la ligne, à gauche de boutons invisibles. Il est gardé même sans rien d'un côté. L'éditeur l'ajoute par « Ajouter un ressort », à la fin de la liste, d'où on le fait glisser à sa place.
- **`title_button_size`** grandit ensemble l'icône, les mots et le cadre des boutons (le retour « ‹ », les déplacements, les réponses, le drapeau, le désabonnement, `text | html | images`, et les commandes d'une réponse). Ce que la ligne dit (le dossier, les pixels, `T`) garde la taille du texte.
- **`title_button_visibility`** : hors survol du titre, `dimmed` estompe les boutons (30 % d'opacité : on devine qu'ils sont là sans qu'ils attirent l'œil, et ils restent cliquables) ; `on_hover` les rend transparents, et ils ne prennent plus les clics. Au survol du titre, ils s'affichent en entier. Dans les deux cas ils gardent leur place : le sujet ne bouge pas et ne change pas de ligne quand le pointeur arrive. Ce que la ligne dit reste, et le « ‹ » de retour aussi. Les commandes d'une réponse restent visibles : on les cherche en écrivant.
- **`transparent_background`** (`docs/thread-display.md`, « Transparent paper ») : `always` rend transparente la feuille d'un mail dans les deux apparences, ce que l'app faisait seule avant ce réglage. `dark_only` la laisse en clair, où un mail blanc garde la page que son auteur a dessinée, et ne la retire qu'en sombre, où Dark Reader la peindrait sinon d'un gris à lui, pas celui de la palette. `never` garde toujours la feuille : blanche en clair, assombrie par Dark Reader en sombre. Les bandeaux colorés, les boutons et les images gardent leurs couleurs dans tous les cas. Le réglage suit l'apparence sans recharger le mail : passé en clair avec `dark_only`, le mail retrouve sa feuille.
- **`title_text`** (`ui.md`, « Titre privé d'une conversation ») : avec `subject`, le lecteur garde l'objet du mail en grand et montre le titre privé petit et grisé au-dessus, derrière son crayon. Avec `private_title`, les deux échangent leur place : le titre privé passe en grand, précédé du crayon à la taille du titre pour qu'on ne le prenne pas pour l'objet du mail, et l'objet passe en petit au-dessus, sans crayon, son infobulle disant « Objet du mail : … ». Le titre privé est souvent plus court et plus parlant que l'objet (« Re: TR: Question rapide »), d'où l'option. Sans titre privé, l'objet s'affiche seul dans les deux cas ; dans une réponse aussi, qui n'a pas de titre privé.

- **La page HTML suit la taille du texte** (ajouté en novembre 2026) : elle est écrite pour un texte de 12 pt, et WebKit la zoome du rapport entre la taille du texte et 12 (× 4/3 à 16 pt), les tailles que le mail écrit en `pt` ou en `px` comprises. Avant, l'app ne grandissait que ses propres tailles : le `12pt` d'un mail d'Outlook restait à 16 px à côté d'un texte de 21. Une mise en page à largeur fixe grandit aussi, et défile horizontalement dans son cadre si elle dépasse la colonne.

- **Le choix mémorisé pour l'expéditeur l'emporte** (`address.body_format`, `ui.md`, « Lecture ») : le thème ne vaut que pour une adresse sans choix (NULL). `vh` et le sélecteur `text | html | images` écrivent toujours une valeur explicite, même égale à celle du thème : un expéditeur passé en `html` sous clean le reste sous geek.
- **Un mail sans partie HTML** s'affiche en texte, quel que soit le thème.
- **`images`** (ajouté en décembre 2026) dit quelles images s'affichent d'elles-mêmes, sans `i`, quand rien n'est mémorisé pour l'expéditeur :
  - `on_demand` (le défaut des quatre thèmes) : aucune. Un thème en `html` ne charge rien sur le réseau.
  - `local` : ce que le mail contient, dessiné sur le Mac sans aucune requête : l'aperçu des images, PDF, fichiers Word et PowerPoint joints (`ui.md`, « Pièces jointes »), que le mail soit authentifié ou non. Les images intégrées au HTML (`cid:`) s'affichent en HTML avec tous les choix.
  - `all` : aussi les images distantes, de tout expéditeur, authentifié ou non. Chacun apprend que le mail a été ouvert, quand, et depuis quelle adresse IP (`ui.md`, « Images distantes ») : l'éditeur l'écrit sous la ligne, après un triangle orange, **tant que cette valeur est choisie** (section 12.5).
  - Dans tous les cas : jamais rien dans Junk, Quarantine et Banned, seuls les mails dépliés, et les pixels de suivi reconnus restent retirés.
  - Un choix `text` ou `html` mémorisé pour l'expéditeur l'emporte, comme pour `body_format`.
  - Une conversation qui a de telles images s'ouvre en mode `images`, même dans un thème en `text` ; les autres gardent `body_format`. Exception avec `local` : si elle a aussi des images distantes, elle s'ouvre en HTML avec ses aperçus, pour que le mot `images` ne dise pas qu'elles sont chargées et que `i` les charge.
  - **Un thème importé ne l'active jamais** : `all` y est ramené à `on_demand` (section 12.8). C'est une décision de confiance, prise devant l'avertissement, pas une présentation reçue avec des couleurs. Un fichier posé à la main dans `themes/` est pris tel quel.
- Ajouté en novembre 2026. Avant, le texte était le défaut de tous les thèmes ; clean et regular, en police proportionnelle, lisent mieux le HTML d'un mail que son texte coupé à 72 colonnes.

### 6.7 Thème minimal

Ajouté en novembre 2026, à partir du thème personnel de l'auteur, qui étendait clean. minimal est clean sans rien qui bouge ni qui attende, dans la police de geek. Il donne toutes les valeurs de clean, sauf celles-ci :

| Clé | clean | minimal | Pourquoi |
| --- | --- | --- | --- |
| `window.bar_size` | `medium` | `small` | Une barre de statut plus discrète |
| `window.bar_height` | 40 | 30 | Sa hauteur suit |
| `window.key_hints` | `false` | `true` | Les blocs rappellent leur touche, comme dans geek |
| `fonts.interface` | `system` | `iA Writer Mono V` | La police de geek, livrée avec l'app |
| `fonts.reading` | `system` | `iA Writer Mono V` | Idem pour les mails |
| `layout.reader_max_width` | 560 | 760 | Une colonne de texte plus large, pour une police à chasse fixe |
| `motion.sidebar_ms` | 120 | 0 | Aucune animation : la colonne des dossiers apparaît aussitôt |
| `motion.popup_ms` | 80 | 0 | Les menus aussi |
| `reader.body_format` | `html` | `text` | Les mails en texte tant que rien n'est choisi pour l'expéditeur, comme dans geek |

Le reste est celui de clean : les couleurs, la liste sur trois lignes, les lignes et les menus arrondis, les boutons rouge, jaune et vert dans la barre (`title_bar = "merged"`). Un test du noyau vérifie que minimal ne diffère de clean que par ces clés.

## 7. Ce que fait l'app

- Elle demande le thème choisi au noyau (`theme_get`) et le redemande à chaque `ThemeChanged` ; la fenêtre est redessinée aussitôt, sans relancer et sans perdre la sélection, la lecture ou la réponse en cours.
- Elle traduit les couleurs du système (`system.accent` → `NSColor.controlAccentColor`…), qui suivent ensuite seules l'apparence et les Réglages Système.
- Elle vérifie que chaque police est installée ou livrée. Une police absente est remplacée (section 5.2) et la barre de statut le dit une fois : « Font "Iosevka" not installed: using the system font ».
- Elle embarque les quatre thèmes livrés résolus (un JSON produit par le noyau), qui servent de repli tant que le noyau n'a pas répondu et à `FakeCore` dans les tests. Un test du noyau vérifie que ce JSON est à jour.
- Les mesures de la liste (largeur de la date, de l'expéditeur, du nombre de messages) sont faites sur le texte réel dans la police du thème, et non plus en nombre de caractères : n'importe quelle police peut arriver.

## 8. Contrat et CLI

- **`theme_get`** renvoie le thème résolu de `ui.theme` : son nom, sa chaîne d'héritage (`["mon-theme", "clean"]`), toutes les clés du catalogue avec leur valeur (couleurs en paires `light` / `dark` ou en noms du système), et ses avertissements. Un `ui.theme` qui ne désigne aucun thème donne le thème par défaut, clean (section 9), avec un avertissement ; `config.toml` n'est pas refusé pour autant.
- **`theme_list`** renvoie les thèmes disponibles : nom, nom affiché, origine (`builtin` ou `user` ; `builtin_modified` a disparu en décembre 2026, section 4), parent, fichier, et l'erreur qui fait refuser son fichier le cas échéant. Le sélecteur `v` `t` de l'app et l'onglet Apparence s'en servent.
- Les méthodes de l'éditeur (`theme_catalog`, `theme_create`, `theme_duplicate`, `theme_set`, `theme_unset`, `theme_rename`, `theme_delete`, `theme_export`, `theme_import`), l'événement `ThemesChanged` et leurs commandes de la CLI sont décrits section 12.10.
- **`config_set_theme {name}`** écrit `ui.theme` dans `config.toml`, en gardant le reste du fichier tel quel (commentaires et ordre compris). C'est, avec `config_set_compose_format` (`edition.md`, section 3), l'une des deux seules écritures de `config.toml` par le noyau en dehors de sa création ; chacune se limite à sa clé.
- **Événement `ThemeChanged`**, émis quand le thème appliqué change : un autre `ui.theme`, ou un fichier de sa chaîne d'héritage modifié et valide. Un fichier refusé émet `ConfigError`.
- **CLI** :
  - `nicemailer theme list` : les thèmes, leur origine et leur parent ;
  - `nicemailer theme check [nom | fichier]` : valide sans appliquer, avec le statut 1 si un fichier est refusé, et affiche les avertissements dont ceux de contraste ;
  - `nicemailer theme show [nom] [--json]` : le thème résolu ;
  - `nicemailer theme defaults <nom>` : le fichier complet d'un thème livré, commenté, pour lire ce qu'il règle ;
  - `nicemailer theme new <nom affiché> --extends <parent>` : crée le thème (`theme_create`, section 12.3), dont le fichier a `extends`, `name` et toutes les clés commentées à la valeur du parent ;
  - `nicemailer config path` liste aussi le dossier `themes/`.

## 9. Choix du thème

- `ui.theme` dans `config.toml` : le nom d'un thème. **Le thème par défaut est clean** (`DEFAULT_THEME`) : c'est celui d'une nouvelle installation, dont `config.toml` laisse `ui.theme` commenté, le parent d'un thème sans `extends` et le thème appliqué à la place d'un thème introuvable ou refusé sans version précédente.
- **Une installation d'avant les thèmes** (NiceMailer 0.2 et avant) garde geek, la seule apparence qu'elle connaissait : au premier démarrage de la version qui apporte les thèmes, le noyau écrit `theme = "geek"` dans `[ui]` de son `config.toml`, sauf si `ui.theme` y est déjà écrit. Il la reconnaît à un `config.toml` sans dossier `themes/` à côté (`config_write::keep_geek_for_earlier_install`, `docs/themes.md`, « The default theme »).
- Au clavier, `v` `t` (Afficher, thème…) dans la fenêtre principale liste les thèmes (`theme_list`) par leur nom affiché, celui en cours en premier ; Return sur l'un l'écrit (`config_set_theme`) et l'applique aussitôt. Un thème refusé est listé avec son erreur et ne peut pas être choisi. La dernière ligne, « Modifier les thèmes… », ouvre l'onglet Apparence des Préférences sur le thème en cours (section 12.1).
- Dans l'onglet Apparence, le bouton « Utiliser ce thème » fait de même (section 12.2).
- Le thème vaut pour toute l'app et toutes ses fenêtres (`ui.md`, « Fenêtres »).
- `ui.title_bar` de `config.toml` est remplacé par `window.title_bar` du thème. Écrit dans `config.toml`, il est encore lu et l'emporte, avec un avertissement qui renvoie au thème ; il sera retiré dans une version suivante.

## 10. Exemple

Un thème personnel, `~/.config/nicemailer/themes/sepia.toml` :

```toml
version = 1
extends = "clean"
name = "Sépia"            # le nom affiché (section 12.3)

[window]
key_hints = true          # garder le rappel des touches de geek
blocks = ["account", "folder", "attributes", "->", "move", "save", "help"]   # sans l'IA ni l'affichage

[fonts]
reading = "Charter"
reading_scale = 1.2

[colors]
background = { light = "#F6F0E4", dark = "#221E18" }
list = { light = "#F6F0E4", dark = "#221E18" }
text = { light = "#3B3025", dark = "#E8DFD0" }
selection = { light = "#EADFC8", dark = "#3A3226" }
```

Et dans `config.toml` :

```toml
[ui]
theme = "sepia"
```

## 11. Tests exigés

- **Lecture** : chaque forme de couleur, de police et de proportion ; chaque cas de refus de la section 3 avec sa ligne et sa clé ; clé inconnue en avertissement ; fichier trop grand.
- **Héritage** : un fichier qui modifie un thème livré ; un thème qui étend un thème du dossier qui étend un thème livré ; `extends` absent ; parent inconnu, cycle, plus de 8 niveaux ; parent refusé (sa dernière version valide sert) ; `blocks` remplacé en entier.
- **Fichiers** : créés commentés au démarrage ; ils donnent exactement les thèmes livrés ; décommenter n'importe quelle ligne donne un fichier valide ; rechargés à chaud ; un thème refusé laisse `config.toml`, `keymap.toml` et les autres thèmes appliqués.
- **Cohérence** : chaque clé du catalogue Rust a son traitement dans l'app et inversement ; les fichiers embarqués reprennent la section 6 ; le JSON embarqué par l'app est à jour ; les thèmes livrés n'ont aucun avertissement de contraste. minimal ne diffère de clean que par les clés de la section 6.7.
- **`config_set_theme`** : il change `ui.theme` et rien d'autre dans le fichier, commentaires compris ; un nom inconnu est refusé.
- **`reader.body_format`** : un expéditeur sans choix s'affiche selon le thème (texte en geek et minimal, HTML en clean et regular) ; un choix mémorisé l'emporte dans tous les thèmes ; un mail sans HTML reste en texte ; changer de thème change l'affichage de la conversation ouverte sans la recharger.
- **App, tests unitaires** : traduction des couleurs du système ; police absente remplacée et signalée ; mesures de la liste dans une police à chasse fixe (identiques aux largeurs d'aujourd'hui) et proportionnelle ; durées à 0 quand les animations sont réduites ; changement de thème à chaud sur `FakeCore` sans perte de la sélection.
- **Éditeur de thèmes** : section 12.13.
- **App, scénarios UI** : les scénarios existants jouent geek, sans changement ; geek doit rester identique au pixel près après le passage aux fichiers (comparaison des captures avant et après). Un scénario par thème livré (disposition, commande de la fenêtre, menu déroulé depuis son bloc ou son bouton, liste, lecteur, en clair et en sombre). Un scénario par variante du catalogue (6.1, 6.3), sur un thème de test qui l'active. Un scénario qui change de thème sans relancer, un autre avec un thème refusé (erreur affichée, thème précédent gardé). Les fixtures des scénarios gagnent un dossier `fixtures/<scénario>.themes/`, copié dans `themes/` de leur noyau.

## 12. Éditeur de thèmes

Spécifié le 9 décembre 2026. L'onglet **Apparence** des Préférences (`ui.md`, « Préférences ») choisit le thème et modifie ceux de l'utilisateur, sans ouvrir de fichier. Chaque type de valeur du catalogue (section 6) a son contrôle. Les quatre thèmes livrés se consultent dans l'éditeur mais ne s'y modifient pas : on crée un thème à partir de l'un d'eux.

### 12.1 Ouverture

- Préférences (⌘,), onglet Apparence, après Comptes, IA et Dossiers, avec l'icône `paintpalette`.
- Depuis la fenêtre principale : la dernière ligne du sélecteur `v` `t`, « Modifier les thèmes… », ouvre l'onglet sur le thème en cours (section 9). Elle n'a pas de touche propre.
- À l'ouverture, le thème sélectionné dans la liste est le thème en cours (`ui.theme`).

### 12.2 Disposition

L'onglet est plus large que les autres : **1 080 points**, à partir de 640 points de haut, redimensionnable en hauteur comme eux (`PreferencesWindow`). Il a trois colonnes.

1. **Les thèmes** (200 points), en deux groupes : « Thèmes livrés » (geek, clean, regular, minimal, dans l'ordre de `BUILTINS`) et « Mes thèmes » (par nom affiché, sans tenir compte de la casse ni des accents).
   - Chaque ligne donne le nom affiché ; le thème en cours a une coche, un thème refusé une icône rouge et son erreur en aide au survol.
   - Sous la liste, trois boutons :
     - **+** est un menu : « Nouveau à partir de » puis chaque thème valide (livrés d'abord, puis ceux de l'utilisateur) ;
     - **Dupliquer** agit sur le thème sélectionné ;
     - **⋯** est un menu : Renommer…, Supprimer…, Révéler dans le Finder, Exporter…, Importer…
   - Les actions qui ne s'appliquent pas à un thème livré (Renommer, Supprimer, Révéler) y sont grisées.
   - Un fichier `.toml` déposé sur la liste est importé (section 12.8).
2. **L'éditeur** (centre, la largeur restante, environ 500 points) : les réglages du thème sélectionné, en sections (section 12.5).
   - En haut, le nom affiché, « À partir de clean » (le parent, cliquable : il sélectionne le parent) et le bouton **Utiliser ce thème** (`config_set_theme`). Ce bouton est grisé pour le thème en cours et pour un thème refusé.
   - Sélectionner un thème dans la liste ne l'applique pas : on peut en modifier un autre que celui en cours.
3. **L'aperçu** (360 points), section 12.7.

**Thème livré sélectionné.** L'éditeur montre ses valeurs, contrôles désactivés, sous un bandeau : « Les thèmes livrés ne se modifient pas. » suivi du bouton « Créer un thème à partir de clean ». Ce bouton fait comme **+**, avec ce parent.

**Thème refusé sélectionné.** L'éditeur ne montre pas de contrôles : il donne l'erreur (fichier, ligne, clé, message, comme `ConfigError`) et les boutons « Ouvrir le fichier » (l'éditeur de texte par défaut du Mac) et « Révéler dans le Finder ». Il revient de lui-même dès que le fichier corrigé est relu (`ThemesChanged`, section 12.10).

### 12.3 Créer, dupliquer, renommer

- **Nom affiché.** Un thème de l'utilisateur a un nom affiché libre, la clé `name` en tête du fichier (`name = "Sépia du soir"`).
  - Il fait de 1 à 40 caractères, sans espace au début ni à la fin.
  - Il est unique sans tenir compte de la casse ni des accents, parmi les thèmes du dossier et les noms des thèmes livrés (Geek, Clean, Regular, Minimal).
  - Sans `name` (fichier écrit à la main), le nom affiché est le nom du fichier.
  - Une version de NiceMailer antérieure à `name` ne le connaît pas : elle l'ignore avec un avertissement (clé inconnue, section 3). Le format reste en `version = 1`.
- **Nom du fichier.** Il est tiré du nom affiché par le noyau :
  - décomposé (NFD), sans les accents, en minuscules ;
  - toute suite de caractères autres que `a-z0-9` devient un tiret, et les tirets du début et de la fin sont retirés ;
  - il est coupé à 40 caractères ; vide, il vaut `theme` ;
  - s'il est déjà pris, ou si c'est un nom de thème livré, il reçoit `-2`, `-3`… (« Sépia du soir » donne `sepia-du-soir.toml`).

  C'est ce nom qu'écrivent `ui.theme` et `extends`.
- **Nouveau à partir de X** (`theme_create {display_name, extends}`).
  - Une feuille demande le nom affiché, prérempli « Nouveau thème » (puis « Nouveau thème 2 »…), et refuse un nom déjà pris en le disant sous le champ.
  - Le noyau écrit le fichier : `version`, `extends = "X"`, `name`, et toutes les clés commentées à la valeur de X (section 3). Le nouveau thème est sélectionné.
  - Il n'est pas appliqué : « Utiliser ce thème » le fait.
- **Dupliquer** (`theme_duplicate {name, display_name}`), prérempli « Copie de X ».
  - D'un thème livré, c'est « Nouveau à partir de » ce thème.
  - D'un thème de l'utilisateur, c'est un thème de même parent avec les mêmes valeurs écrites. Le noyau copie le fichier tel quel, commentaires et clés inconnues compris, et ne change que `name`.
  - La copie a donc le parent de l'original : elle ne l'étend pas. La copie et l'original restent indépendants.
- **Renommer…** (`theme_rename {name, display_name}`) change le nom affiché et le nom du fichier. Le noyau fait, dans cet ordre :
  1. il écrit le nouveau fichier ;
  2. il réécrit `extends` dans les fichiers des thèmes qui en héritent ;
  3. il réécrit `ui.theme` si c'était le thème en cours (même écriture que `config_set_theme`) ;
  4. il supprime l'ancien fichier.

  Une panne entre deux étapes laisse deux fichiers au même `name`. Au démarrage suivant, le second est refusé (nom déjà porté, section 3), et rien n'est perdu.

### 12.4 Supprimer, ce qui ne se fait pas

- **Supprimer…** demande confirmation (« Supprimer le thème « Sépia » ? Son fichier sera mis à la Corbeille. »).
  - Le fichier va à la Corbeille de macOS, d'où il se récupère : il n'est pas effacé.
  - C'est le thème en cours : l'app passe d'abord à son parent (`config_set_theme`).
  - Il est le parent d'autres thèmes : la suppression est refusée, et le message les nomme (« Sépia clair et Sépia nuit étendent ce thème »).
- **Le parent ne change pas** dans l'éditeur : on duplique ou on recrée. `extends` reste modifiable à la main dans le fichier (section 4).

### 12.5 Sections de l'éditeur

Les 65 clés du catalogue sont rangées par zone de l'écran, pas par table du fichier : `row_radius` (la liste) et `popup_radius` (les menus) sont dans la même table `[layout]` mais pas au même endroit de l'écran. Chaque section se replie, d'un clic sur son titre entier, pas seulement sur son chevron. L'onglet s'ouvre avec la seule section Polices dépliée, à chaque ouverture (décembre 2026) : une section repliée ne construit pas ses lignes, et construire les 64 lignes faisait l'essentiel du temps d'ouverture (environ 0,7 s, ramené à environ 0,3 s). L'état replié n'est donc plus gardé d'une ouverture à l'autre : une section dépliée une fois le resterait, et l'onglet redeviendrait lent. Une recherche ou « Seulement les valeurs modifiées » déplie toutes les sections, pour que leurs lignes se voient. Dans chaque section, les clés suivent l'ordre ci-dessous.

| Section | Clés |
| --- | --- |
| Polices | `fonts.interface`, `fonts.reading`, `fonts.reading_scale`, `fonts.reading_line_spacing`, `fonts.title_scale` |
| Fenêtre et barre | `window.bar_type`, `window.title_bar`, `window.bar_size`, `window.bar_height`, `window.block_style`, `window.block_labels`, `window.key_hints`, `window.bar_line`, `window.blocks`, `window.default_columns`, `layout.separators`, `layout.scrollers`, `motion.sidebar_ms` |
| Liste | `window.list_layout`, `layout.row_height`, `layout.row_radius`, `layout.row_inset`, `layout.zebra` |
| Lecteur | `reader.body_format`, `reader.images`, `layout.reader_max_width`, `layout.reader_title_padding`, `layout.message_cards`, `layout.avatars`, `layout.attachments`, `reader.html_min_font_size`, `reader.transparent_background`, `reader.title_actions`, `reader.title_button_size`, `reader.title_button_visibility`, `reader.title_text` |
| Menus et panneaux | `layout.menu_row_height`, `layout.menu_keys`, `layout.popup_radius`, `layout.popup_padding`, `layout.popup_shadow`, `motion.popup_ms` |
| Couleurs | Fonds : `background`, `sidebar`, `list`, `bar`, `popup`. Textes : `text`, `reading_text`, `muted`, `selection_text`, `error`. Accents : `accent`, `accent_text`, `virtual_folder`, `unread`, `flag`. Sélection et marques : `selection`, `marked`, `marked_bar`. Traits : `separator`. |

- **Un avertissement sous la ligne** (décembre 2026) quand la valeur choisie expose l'utilisateur : `reader.images = "all"` seulement. Un texte affiché en entier tant que la valeur est là, plutôt qu'un dialogue, fermé puis oublié, ou une infobulle, jamais lue.
- **Une ligne par clé** : son libellé, son contrôle (section 12.6) et, au survol du libellé, une infobulle qui explique l'option (décembre 2026 : toutes les clés, dont beaucoup sont peu utilisées ou peu évidentes).
  - L'infobulle dit ce que fait l'option et où cela se voit dans la fenêtre (« la colonne des dossiers », « la ligne de titre du lecteur ») ; pour une clé à choix, elle explique chaque choix par le mot que montre son contrôle (« Estompés : à peine visibles… »), de sorte qu'on la lise contrôle sous les yeux. Pour un interrupteur, elle dit ce que fait « Non » quand ce n'est pas évident.
  - Le libellé et l'infobulle sont localisés dans les 18 langues de l'app (String Catalog), à partir du rôle de la clé (section 6) ; ils ne reprennent pas le texte anglais du catalogue Rust. Un test vérifie, langue par langue, que l'infobulle d'une clé à choix contient le mot de chacun de ses choix.
  - Une seule infobulle par ligne, sur le libellé : une seconde sur la ligne entière, autour de la première, la masquait vraisemblablement (laquelle de deux `.help` imbriqués s’affiche n’est pas défini par SwiftUI). L'origine d'une valeur héritée s'ajoute donc à la fin de l'infobulle du libellé (voir plus bas).
  - Une longueur rappelle dans son aide qu'elle est donnée « pour un texte de 12 pt » et suit la taille du texte (section 5.3). Une durée rappelle qu'elle tombe à 0 quand Réglages Système réduit les animations.
- **Valeur héritée ou propre.**
  - Une clé écrite dans le fichier du thème a, devant son libellé, une pastille de la couleur d'accent, et au bout de sa ligne un bouton ↺ (`theme_unset`). L'aide de ce bouton dit « Revenir à la valeur de clean : 8 pt ». Pendant qu'un autre thème choisi est lu, l'éditeur garde le précédent à l'écran, sans aucune pastille : un thème livré écrit lui-même toutes ses clés, et jugé comme le thème de l'utilisateur choisi, chaque ligne en recevait une un instant.
  - Une clé héritée n'a ni l'une ni l'autre ; l'infobulle de son libellé finit par le thème ou la palette d'où vient sa valeur (« Valeur de Clean »). Un thème livré, qui ne se modifie pas, ne le dit pas.
  - L'en-tête de chaque section compte ses clés propres (« Liste · 2 modifiées »).
  - Un filtre en haut de l'éditeur, « Seulement les valeurs modifiées », masque les autres lignes.
- **Avertissements.** Un avertissement du noyau qui porte sur une clé (contraste, police absente, clé inconnue) s'affiche sur sa ligne : un triangle orange, le message en aide. Un avertissement sans clé s'affiche sous l'en-tête de l'éditeur.
- **Recherche.** Un champ de recherche en haut de l'éditeur filtre les lignes sur le libellé, l'aide et le nom de la clé (`row_height`).

### 12.6 Un contrôle par type

Le contrôle d'une clé se déduit de son type dans le catalogue (`theme_catalog`, section 12.10) : une clé ajoutée au catalogue a un contrôle sans code de plus, et ne manque que de son libellé, qu'un test exige (section 12.13). Seule `window.default_columns` a un contrôle choisi par son nom (le segmenté plutôt que le curseur).

| Type (section 6) | Contrôle | Détails |
| --- | --- | --- |
| Choix (`Choice`) | Contrôle segmenté, ou menu déroulant s'il ne tient pas | Toutes les clés ont 2 ou 3 choix, chacun avec un libellé localisé (`status_bar` : « Barre de statut »). Au-delà de 4 choix, un menu déroulant prendrait la place. Les segments d'un contrôle macOS ont tous la largeur du plus large : avec des mots longs (le français, l'allemand) ou un grand texte, le segmenté peut ne pas tenir à côté du libellé ; le choix est alors un menu déroulant (décembre 2026 ; avant, la ligne débordait et poussait l'éditeur sur la liste des thèmes, dont les clics ne passaient plus). L'éditeur reste dans sa colonne quoi qu'il arrive : ce qui la dépasserait est coupé à droite, jamais dessiné sur la liste. |
| Booléen | Interrupteur | `Toggle` en style `switch`, comme dans Réglages Système. |
| Entier borné (`Int`) | Curseur, champ et flèches | Pas de 1. Le champ suit l'unité (« 24 pt », « 120 ms ») et accepte la saisie : une valeur hors des bornes est ramenée à la borne la plus proche quand on valide (Return ou sortie du champ), un texte qui n'est pas un nombre rend la valeur précédente. Les bornes sont aux deux bouts du curseur. |
| Entier ou 0 (`IntOrZero`) | Interrupteur puis le contrôle précédent | L'interrupteur dit ce que vaut 0 : « Hauteur du texte » (`menu_row_height`), « Toute la largeur » (`reader_max_width`), « Aucun minimum » (`html_min_font_size`). Allumé, le curseur est grisé et la valeur écrite est 0. Éteint, le curseur reprend la dernière valeur non nulle de la session, sinon celle du parent si elle n'est pas nulle, sinon une valeur par défaut propre à la clé : 22, 560 et 11. Un curseur seul ne convient pas : rien n'existe entre 0 et la borne basse. |
| Nombre (`Float`) | Curseur et champ, en pour cent | Pas de 0,05, affiché « 115 % » pour 1,15. Le champ accepte « 112 » ou « 112 % » et garde deux décimales à l'écriture (1,12). |
| Colonnes (`window.default_columns`) | Segmenté « 1 », « 2 », « 3 » | Un curseur pour trois valeurs serait plus lent à lire et à régler. |
| Couleur | Forme, puis échantillons | Voir dessous. |
| Police | Menu de polices | Voir dessous. |
| Blocs (`Blocks`) | Bande ordonnée | Voir dessous. |
| Noms (`Names`) | Liste ordonnée à cases | Voir dessous. |

**Couleur.** Une ligne de couleur a un menu de forme et une ou deux pastilles.

- Le **menu de forme** propose les trois écritures de la section 5.1 :
  - **Même couleur** (`"#RRGGBB"` ou `"#RRGGBBAA"`) : une pastille ;
  - **Claire et sombre** (`{ light, dark }`) : deux pastilles côte à côte, marquées ☀︎ et ☾ ;
  - **Couleur du système** (`"system.<nom>"`) : une pastille et le nom localisé de la couleur (« Accent », « Libellé secondaire »).
- **Changer de forme** reprend la couleur en cours, si bien que le changement ne se voit pas :
  - de Même couleur vers Claire et sombre, les deux pastilles valent la couleur unique ;
  - de Claire et sombre vers Même couleur, la couleur gardée est celle de l'apparence affichée par l'aperçu ;
  - d'une couleur du système vers l'une des deux autres formes, chaque apparence reçoit la valeur que macOS donne à cette couleur dans cette apparence, en hexadécimal, au moment du changement. Elle ne suit plus ensuite l'accent ni le contraste augmenté.
- **Un clic sur une pastille** ouvre un popover d'échantillons :
  - « Couleurs de ce thème » : les couleurs distinctes que le thème utilise déjà, dans l'apparence de la pastille, pour en réutiliser une sans recopier son code ;
  - « Couleurs du système » : les 20 noms de la section 5.1, chacun dessiné dans l'apparence de la pastille, son nom en aide. En choisir une passe la clé en forme Couleur du système ;
  - un champ hexadécimal (`#RRGGBB` ou `#RRGGBBAA`, `#` facultatif, mis en majuscules à l'écriture). Une saisie invalide reste en rouge et n'est pas écrite ;
  - « Autres couleurs… » ouvre le panneau des couleurs de macOS (`NSColorPanel`, avec l'opacité), dont chaque changement est pris comme un glissement de curseur (section 12.7).
- **Le contraste** des paires vérifiées par le noyau (section 6.5, `CONTRAST_PAIRS`) s'affiche sur les deux lignes de la paire quand il est sous 4,5:1. Le triangle orange donne le message, par exemple : « Contraste 3,2:1 avec Liste, en sombre (4,5:1 recommandé) ». C'est un avertissement : rien n'est refusé.

**Police.** Un bouton montre le nom de la police, écrit dans cette police. Un clic ouvre un popover.

- En haut sont proposées les quatre polices du système : « Système (SF Pro) », « Système, chasse fixe (SF Mono) », « Système, serif (New York) » et « Système, arrondie (SF Pro Rounded) ». Viennent ensuite les familles livrées avec l'app (iA Writer Mono V), puis toutes les familles installées sur le Mac (`NSFontManager.availableFontFamilies`).
- Un champ de recherche et un filtre « Toutes », « Chasse fixe », « Proportionnelles » réduisent la liste. Chaque famille est écrite dans sa propre police.
- Une police nommée par le thème mais absente du Mac (thème importé) est montrée « Iosevka (absente) » en rouge, avec en aide la police qui la remplace (section 7).

**Blocs** (`window.blocks`). Une bande imite la barre, sur une seule ligne et sur toute la largeur de l'éditeur, sous le libellé de la clé : un jeton par élément, dans l'ordre, l'icône de chaque bloc au-dessus de son nom, `|` dessiné comme un espace étroit en pointillés et `->` comme un ressort qui prend la place restante et pousse la suite à droite, comme dans la fenêtre. Quand les noms ne tiennent pas sur la ligne, la bande ne montre que les icônes, comme la barre dans une fenêtre étroite ; le nom reste dans l'aide du jeton.

- Dessous, « Ajouter » donne les blocs absents de la bande et les deux séparateurs, toujours disponibles : un clic ajoute à la fin, un glisser ajoute à l'endroit voulu.
- Un glisser vise un emplacement entre deux jetons, pas un jeton : la moitié gauche d'un jeton place avant lui, la moitié droite après. Pendant le glisser, une barre de la couleur d'accent montre cet emplacement et le jeton déplacé s'estompe ; aucune barre de part et d'autre du jeton déplacé, où rien ne changerait.
- Un jeton se déplace en le glissant, et se retire en le ramenant sur « Ajouter » (qui s'éclaire alors) ou par son ×, montré au survol et sur le jeton choisi.
- Au clavier : flèches pour choisir un jeton, ⌘← ⌘→ pour le déplacer, Suppr pour le retirer.
- Un bloc apparaît une fois au plus, les séparateurs autant de fois qu'on veut (section 6.1). La bande rappelle sous elle qu'un bloc retiré est masqué, pas désactivé : sa touche marche toujours (section 2).

**Noms** (`reader.title_actions`). Une ligne par contrôle de la ligne de titre (section 6.6), avec une case, son nom localisé et une poignée de glissement.

- Les cases cochées, en haut, donnent l'ordre écrit.
- « Ajouter un espace » met un `|` à la fin des lignes cochées, à glisser à sa place ; une ligne d'espace a un bouton − à la place de la case, qui la retire.
- « Ajouter un ressort » met le `->` à la fin des lignes cochées, de même ; le bouton est grisé tant qu'un ressort est dans la liste. Sa ligne a aussi un bouton −.
- Décocher une ligne l'envoie dans un groupe « Masqués » en bas ; la cocher la remet à la fin des lignes affichées.
- La même phrase rappelle que la touche d'un contrôle masqué marche encore.

### 12.7 Appliquer, aperçu, annulation

- **Pas de bouton Enregistrer.** Chaque changement s'écrit dans le fichier du thème, comme dans les autres onglets (`ui.md`, « Préférences »).
- **Quand le fichier est écrit.**
  - Un interrupteur, un segmenté ou un choix de menu est écrit aussitôt.
  - Un curseur est écrit quand on le relâche. Pendant le glissement, seul l'aperçu change : sans cela, chaque pas donnerait une écriture, un événement de fichier et un `ThemeChanged`, des dizaines de fois par seconde.
  - Le panneau des couleurs de macOS n'a pas de relâchement : sa couleur est écrite 400 ms après son dernier changement.
  - Un champ est écrit quand on le valide (Return ou sortie du champ).
- **Où se voit le changement.** L'aperçu (dessous) suit chaque changement, même pendant un glissement : l'app pose les valeurs en cours sur le thème résolu sans attendre le noyau. Si le thème modifié est le thème en cours, la fenêtre principale suit à chaque écriture (`ThemeChanged`, section 8).
- **L'aperçu.**
  - Il dessine une fenêtre principale réduite : barre de statut ou barre d'outils, colonne des dossiers, liste de quatre mails (l'un non lu, l'un sélectionné, l'un marqué, l'un avec un drapeau) et lecteur ouvert sur un message avec une pièce jointe.
  - Dessous, un menu ouvert montre les clés de la section Menus et panneaux.
  - Il emploie les vues mêmes de la fenêtre principale, avec un jeu de données fixe, inventé et localisé, qui ne vient pas du noyau. Ce n'est pas un dessin qui les imite : il ne peut pas diverger.
  - Il est dessiné à la taille réelle puis réduit pour tenir dans sa colonne.
  - En haut, un segmenté « Clair », « Sombre », « Système » choisit l'apparence de l'aperçu seul ; « Système » par défaut.
  - Dessous, la taille du texte (`ui.text_size`) avec − et +, qui font ce que font ⌘− et ⌘+ : c'est un réglage global, et l'onglet le dit (« Taille du texte : 13 pt, pour tous les thèmes »).
- **Revenir à la valeur du parent** : le bouton ↺ de la ligne (section 12.5).
- **Annuler.** ⌘Z et ⇧⌘Z annulent et rétablissent les écritures faites dans l'onglet depuis son ouverture.
  - Chaque écriture enregistre son inverse : `theme_set` de l'ancienne valeur, ou `theme_unset` si la clé était héritée.
  - Un glissement de curseur compte pour une seule écriture.
  - Les créations, duplications, renommages, suppressions et imports ne s'annulent pas : la Corbeille garde un thème supprimé.
  - L'historique se vide à la fermeture de la fenêtre des Préférences.

### 12.8 Exporter, importer

- **Exporter…** (`theme_export {name, flatten}`) propose d'enregistrer `<nom>.toml` dans un panneau d'enregistrement. Le noyau donne le texte du fichier tel quel (commentaires compris), et l'app l'écrit à l'endroit choisi.
  - Si le parent est un thème de l'utilisateur, le panneau ajoute une case, cochée par défaut : « Inclure les valeurs de « Sépia » ». Le destinataire n'a pas ce thème, et sans lui le fichier serait refusé.
  - Cochée, le noyau écrit un fichier qui étend le thème livré au bout de la chaîne d'héritage, avec toutes les valeurs que la chaîne fixe au-dessus de lui (et seulement celles-là).
- **Importer…** (le menu ⋯, ou un fichier déposé sur la liste) : l'app lit le fichier choisi et en envoie le texte et le nom au noyau (`theme_import {text, file_name}`). Le noyau le valide comme un fichier du dossier (section 3).
  - Il est refusé en entier, avec la ligne et la clé, s'il est invalide, ou s'il étend un thème qu'on n'a pas.
  - Sans `extends`, et si le nom du fichier est celui d'un thème livré (un `clean.toml` d'avant décembre 2026), il étend ce thème livré ; sinon le thème par défaut, avec un avertissement.
  - Son nom affiché est `name`, sinon le nom du fichier. S'il est déjà pris, il reçoit « (2) », « (3) »…
  - Le thème importé est sélectionné, pas appliqué.
  - `reader.images = "all"` y devient `on_demand` : on n'accepte pas de signaler ses ouvertures de mails en important des couleurs (section 6.6).
- Un thème ne contient que des données (section 2) : importer celui de quelqu'un d'autre ne fait rien de plus que l'afficher.

### 12.9 Écriture des fichiers par le noyau

- **Le noyau seul écrit** : l'app n'écrit jamais dans `themes/`. Toute écriture passe par les méthodes de la section 12.10.
- **Les modifications à la main sont gardées.** Chaque écriture relit le fichier sur le disque et le modifie par `toml_edit`, comme `config_set_theme` le fait pour `config.toml` : commentaires, ordre, clés inconnues (d'une version plus récente) et mise en forme sont gardés. Une modification à la main faite pendant que l'éditeur est ouvert n'est donc jamais perdue.
  - Une clé commentée (`# row_height = 30   # hauteur d'une ligne`) qui reçoit une valeur est décommentée sur place, avec son commentaire de rôle.
  - `theme_unset` recommente la ligne, avec la valeur du parent.
  - Une clé absente du fichier est ajoutée à la fin de sa table ; la table est créée si elle manque.
- **Validation avant écriture.** Le noyau valide le fichier qui résulterait de l'écriture (section 3). S'il serait refusé, rien n'est écrit et la méthode renvoie l'erreur. Un fichier refusé sur le disque n'est pas modifié par l'éditeur (`theme_file_invalid`) : on le corrige à la main.
- **Écriture atomique.** Le noyau écrit un fichier temporaire du même dossier, puis le renomme : une panne ne laisse jamais un fichier à moitié écrit.
- **Écritures d'un même thème en série.** Un verrou par thème du noyau les ordonne, si bien que deux écritures rapides ne s'écrasent pas.
- **Pas d'aller-retour.** Le noyau applique l'écriture en mémoire et émet `ThemeChanged` ou `ThemesChanged` une seule fois. L'événement de fichier qui suit est ignoré, car le texte relu est celui qu'il vient d'écrire (`FileState.text`).
- **Thème livré** : toute écriture est refusée (`theme_builtin_readonly`).

### 12.10 Contrat et CLI

| Méthode | Paramètres | Résultat | Erreurs |
| --- | --- | --- | --- |
| `theme_catalog` | aucun | Les clés du catalogue (table, nom, type, bornes ou choix), les noms des couleurs et des polices du système, les blocs, les contrôles de la ligne de titre | aucune |
| `theme_get` | `name` facultatif (défaut : `ui.theme`) | Comme aujourd'hui (section 8), plus `display_name`, `file`, `parent`, et pour chaque clé `origin`, le thème de la chaîne qui fixe sa valeur. Les avertissements portent `key` quand ils concernent une clé ; les paires de couleurs sous 4,5:1 sont aussi dans `contrast`, chacune avec `key`, `other_key`, `appearance` et `ratio`, et `notices` donne ce qu'il faut dire une fois (section 12.11). | `theme_unknown` |
| `theme_create` | `display_name`, `extends` | `name` | `theme_name_taken`, `theme_name_invalid`, `theme_unknown` |
| `theme_duplicate` | `name`, `display_name` | `name` | les mêmes |
| `theme_set` | `name`, `values` (une liste de `{key, value}`, appliquée en entier ou pas du tout) | Le thème tel qu'il est devenu (comme `theme_get`) | `theme_builtin_readonly`, `theme_file_invalid`, `theme_value_invalid` (avec la clé et la raison : hors des bornes, choix inconnu…), `theme_unknown` |
| `theme_unset` | `name`, `keys` | Le thème tel qu'il est devenu | les mêmes, sauf `theme_value_invalid` |
| `theme_rename` | `name`, `display_name` | le nouveau `name` | `theme_builtin_readonly`, `theme_name_taken`, `theme_name_invalid`, `theme_unknown` |
| `theme_delete` | `name` | aucun | `theme_builtin_readonly`, `theme_has_children` (avec leurs noms), `theme_unknown` |
| (toutes les écritures) | | | `theme_not_written` : le disque refuse (fichier impossible à écrire, à renommer ou à mettre à la Corbeille) |
| `theme_export` | `name`, `flatten` | `text`, `file_name` | `theme_unknown`, `theme_file_invalid` |
| `theme_import` | `text`, `file_name` | `name` | `theme_import_invalid` (avec ligne, clé et message), `theme_unknown` (parent absent) |

- Une valeur est donnée en JSON sous la forme de `theme_get` : nombre, booléen, chaîne, `{light, dark}` ou liste.
- **`theme_get` d'un thème refusé** renvoie sa dernière version valide, s'il en a une, et l'erreur.
- **Événement `ThemesChanged {names}`** : émis quand un thème du dossier est créé, modifié, renommé, supprimé, importé ou refusé, par l'éditeur comme à la main. `names` liste les thèmes touchés, y compris ceux qui en héritent. L'onglet Apparence s'en sert pour suivre la liste et le thème sélectionné. `ThemeChanged` reste réservé au thème appliqué (section 8).
- **CLI**, chaque commande par sa méthode (`nm_api::method`) :
  - `nicemailer theme new <nom affiché> --extends <parent>` (`theme_create`) ;
  - `nicemailer theme duplicate <nom> <nom affiché>` ;
  - `nicemailer theme set <nom> <table.clé> <valeur>`, la valeur écrite en TOML (`24`, `true`, `'"#F6F0E4"'`, `'{ light = "#F6F0E4", dark = "#221E18" }'`) ;
  - `nicemailer theme unset <nom> <table.clé>…` ;
  - `nicemailer theme rename <nom> <nom affiché>` ;
  - `nicemailer theme delete <nom>` ;
  - `nicemailer theme export <nom> [--flatten] [-o <fichier>]` (sur la sortie standard sans `-o`) ;
  - `nicemailer theme import <fichier>`.

  `docs/contract.md` et `docs/themes.md` les décrivent.

### 12.11 Migration des fichiers des thèmes livrés

Au premier démarrage de la version qui apporte l'éditeur, puis à chaque démarrage tant qu'un tel fichier existe, le noyau traite chaque fichier de `themes/` qui porte le nom d'un thème livré, avant de lire les autres.

- **Sans aucune clé décommentée** (le fichier créé par le noyau, jamais touché) : il est mis à la Corbeille.
- **Avec des clés** (l'utilisateur a modifié le thème livré) :
  1. il devient un thème de l'utilisateur, `<nom>-perso.toml` (`-perso-2`… si le nom est pris), avec `extends = "<nom>"` et `name = "Clean (perso)"` en tête, le reste du fichier tel quel ;
  2. les thèmes qui étendaient ce thème livré étendent désormais le thème migré, pour garder l'apparence qu'ils avaient ;
  3. si `ui.theme` le nommait, il nomme le thème migré ;
  4. la barre de statut le dit une fois : « Your changes to the theme clean are now the theme “Clean (perso)” ».
- **Un fichier refusé** est migré de la même façon, avec son erreur : il reste refusé sous son nouveau nom, et `ui.theme` passe au thème livré.
- L'apparence de l'app est donc la même avant et après la migration.

### 12.12 Ce qui reste hors de l'éditeur

- Changer le parent d'un thème (section 12.4).
- Lier deux couleurs (« `sidebar` suit `background` ») : le format n'a pas de référence entre clés. Les échantillons « Couleurs de ce thème » (section 12.6) en tiennent lieu.
- Mettre en évidence, dans l'aperçu, l'élément d'une clé survolée : plus tard.
- Accès au clavier façon geek (touches d'une lettre) : l'onglet suit les contrôles standard du Mac (`ui.md`, « Préférences »), avec Tab et les flèches.

### 12.13 Tests exigés

**Noyau** :
- chaque méthode de la section 12.10 avec ses erreurs ;
- `theme_set` garde les commentaires, l'ordre et les clés inconnues ; il décommente une clé commentée sur place, ajoute une clé absente à sa table, crée la table qui manque ;
- `theme_unset` recommente une ligne avec la valeur du parent ;
- une écriture qui rendrait le fichier invalide n'écrit rien ;
- une écriture sur un fichier refusé ou un thème livré est refusée ;
- une écriture n'émet qu'un événement ;
- deux écritures concurrentes sur un même thème donnent les deux valeurs ;
- nom du fichier tiré du nom affiché (accents, ponctuation, 40 caractères, collisions, noms des thèmes livrés) ; nom affiché en double refusé ;
- renommage : `extends` des thèmes qui en héritent et `ui.theme` réécrits ;
- suppression : thème en cours remplacé par son parent, refus d'un thème qui a des héritiers ;
- `theme_export` avec et sans `flatten`, et `theme_import` d'un export redonne les mêmes valeurs résolues ;
- import d'un fichier invalide, d'un parent absent, d'un `clean.toml` sans `extends` ;
- migration (section 12.11) : fichier intact, fichier modifié, thèmes qui en héritaient, `ui.theme`, fichier refusé, nom `-perso` déjà pris ;
- `origin` de chaque clé dans `theme_get` ;
- avertissements de contraste avec leur clé, l'autre clé, l'apparence et le rapport.

**CLI** : chaque commande de la section 12.10 ; `contract_doc.rs` les trouve dans `docs/contract.md`.

**App, tests unitaires** (`FakeCore`) :
- chaque clé du catalogue a une section, et une seule, et un libellé et une aide en anglais et en français ;
- le contrôle déduit de chaque type ;
- bornes et saisie invalide des champs (ramenée, refusée) ;
- `IntOrZero` : interrupteur, valeur gardée, valeur par défaut ;
- pourcentages des `Float` ;
- conversions entre les trois formes de couleur, couleur du système comprise dans chaque apparence ;
- champ hexadécimal ;
- bande des blocs (ajout, déplacement, retrait, séparateurs répétés, bloc unique) ;
- liste des contrôles de titre ;
- un glissement donne une seule écriture et un aperçu à chaque pas ;
- délai de 400 ms du panneau des couleurs ;
- ⌘Z et ⇧⌘Z, y compris le retour à une valeur héritée ;
- contrôles désactivés sur un thème livré ;
- éditeur d'un thème refusé ;
- rechargement sur `ThemesChanged` pendant l'édition ;
- dernière ligne du sélecteur `v` `t`.

**App, scénarios UI** (`.uiscript`, avec captures en clair et en sombre) :
- ouverture de l'onglet depuis `v` `t` ;
- thème livré en lecture seule puis « Créer un thème à partir de » ;
- un scénario en français à 16 pt (`theme-editor-narrow.uiscript`) : un choix trop large devient un menu, la liste des thèmes reste cliquable ;
- un scénario par type de contrôle (segmenté, interrupteur, curseur avec champ, entier ou 0, pour cent, couleur dans ses trois formes avec le popover d'échantillons, police avec recherche, blocs, contrôles de titre) qui vérifie la valeur écrite (`Runner.state()`) et l'aperçu ;
- modification du thème en cours, visible dans la fenêtre principale ;
- ↺ et le filtre « Seulement les valeurs modifiées » ;
- avertissement de contraste ;
- dupliquer, renommer, supprimer (thème en cours, thème qui a des héritiers) ;
- importer, exporter ;
- thème refusé ;
- fixture avec un `clean.toml` modifié, migré au démarrage.
