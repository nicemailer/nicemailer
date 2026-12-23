# NiceMailer : raccourcis clavier

Statut : validé et implémenté (novembre 2026 ; `docs/keymap.md`). Section 12, l'onglet Réglages > Raccourcis : proposée (décembre 2026), à valider, pas encore implémentée. Complète `configuration.md` (un troisième fichier de configuration) et `ui.md` (les touches qui y sont citées sont celles par défaut).

## 1. Objet

Ce document spécifie comment l'utilisateur redéfinit les touches de l'app : le fichier `keymap.toml`, sa notation, ses contextes, le catalogue des actions et la façon dont l'app s'en sert.

## 2. Principes

- **Un fichier, et un onglet des Réglages qui l'écrit.** Les touches sont dans `keymap.toml`, que le noyau crée commenté au premier démarrage. L'utilisateur l'édite et vérifie le résultat avec `nicemailer keymap check`, ou passe par l'onglet Réglages > Raccourcis (section 12, décembre 2026), qui écrit le même fichier, ligne à ligne, par le noyau. Le fichier reste la seule source : l'onglet ne garde rien de son côté et suit les modifications faites à la main. Ce que l'onglet ne sait pas faire (menus de l'utilisateur, touche d'une action dans un contexte enfant) reste possible dans le fichier. Le fichier se versionne et se partage avec les dotfiles ; NiceMailer ne le synchronise pas entre Mac.
  (Jusqu'en décembre 2026, ce principe excluait toute interface de modification. Il a été révisé quand l'onglet Dossiers a commencé à écrire `[menu.goto]` : des touches modifiables à un seul endroit de l'app, et pas ailleurs, n'étaient plus cohérentes.)
- **Une touche donne une action.** Le fichier associe des touches à des actions nommées, contexte par contexte (section 5). Une table TOML ne peut pas contenir deux fois la même clé et le parseur le refuse : deux actions sur la même touche d'un même contexte sont impossibles par construction.
- **Le fichier ne contient que les différences.** Une touche absente garde son action par défaut. `"none"` retire une touche par défaut. Il n'existe pas d'option pour partir d'une keymap vide.
- **Une seule source de vérité.** L'aide (`?`), la barre de statut, les menus, la colonne des dossiers, la barre de menus de macOS et les textes d'aide des sélecteurs affichent les touches effectives et non des touches écrites dans le code. Une touche reconfigurée n'est jamais fausse à l'écran.
- **Mêmes touches pour tous les thèmes.** Les thèmes ne sont que des variations graphiques : la keymap ne dépend pas du thème.
- **Le noyau lit le fichier.** Comme pour `config.toml` (`configuration.md`, section 2), c'est le noyau qui lit, valide et surveille le fichier ; l'app reçoit la keymap résolue par le contrat.

## 3. Emplacement, création, lecture

- Le fichier est `keymap.toml`, **dans le dossier de `config.toml`** (`~/.config/nicemailer/`, ou celui désigné par `NICEMAILER_CONFIG`). La même variable déplace ainsi les trois fichiers.
- **Création au démarrage** : le fichier est créé s'il manque, selon les règles de `configuration.md`, section 3. Les en-têtes de tables ne sont pas commentés ; chaque touche par défaut est écrite commentée et suivie de son rôle (`# d = "mail.archive"   # done (archive)`). Il suffit d'enlever le `# ` et de changer l'action. Un fichier existant n'est jamais modifié.
- **Lecture** : au démarrage, puis à chaque changement (FSEvents), sans redémarrage.
- **Indépendant des deux autres fichiers** : une keymap invalide ne fait pas refuser `config.toml` ni `accounts.toml`, et inversement. Une faute dans un raccourci ne doit pas désactiver les comptes.
- **Fichier invalide : refusé en entier.** Le noyau garde la keymap précédente et émet `ConfigError {file: "keymap.toml", line, message}`. L'app l'affiche en rouge dans la barre de statut, avec la ligne, jusqu'à ce que le fichier soit corrigé (il n'y a pas encore de bandeau pour les fichiers de configuration). Au démarrage, sans keymap précédente, ce sont les valeurs par défaut. Sont invalides :
  - une syntaxe TOML incorrecte ;
  - une touche mal écrite ;
  - un contexte ou un menu inconnu ;
  - une action interdite dans son contexte (section 6) ;
  - une touche réservée (section 4.4) ;
  - une touche de caractère, ou une touche nécessaire à l'éditeur, dans un contexte de saisie (section 5.2) ;
  - deux écritures d'une même touche dans une table (`J` et `shift-j`) ;
  - un menu vide ou inaccessible quand il est appelé.
- **Action inconnue : avertissement**, pas erreur. La ligne est ignorée et `keymap check` la signale. Une keymap écrite pour une version plus récente de NiceMailer reste ainsi lisible par une plus ancienne, comme une clé inconnue de `config.toml`.
- **Version du format** : `version = 1`.

## 4. Notation des touches

### 4.1 Caractères

Une touche sans ⌃, ⌥ ni ⌘ s'écrit **par le caractère qu'elle produit** : `j`, `J`, `?`, `*`, `@`, `;`, `/`. `J` implique Shift ; `shift-j` est accepté et vaut `J`. Le caractère produit dépend de la disposition du clavier, et c'est voulu : `?` est la touche `?`, en QWERTY comme en AZERTY. Une clé TOML qui n'est pas une lettre ou un chiffre se met entre guillemets : `"?" = "help.show"`.

### 4.2 Touches nommées

`space`, `enter`, `tab`, `esc`, `backspace` (⌫), `del` (⌦), `up`, `down`, `left`, `right`, `home`, `end`, `pageup`, `pagedown`, `f1` à `f12`. Pour une touche nommée, Shift s'écrit explicitement : `shift-space`, `shift-down`, `shift-tab`.

### 4.3 Modificateurs

`ctrl-`, `alt-` (⌥), `shift-`, `cmd-`, dans n'importe quel ordre : `cmd-shift-a` et `shift-cmd-a` sont la même touche. Avec ⌃, ⌥ ou ⌘, la touche est **celle qu'on lit sur le clavier**, en minuscule, et non le caractère produit. ⌥ produit des caractères sur Mac (⌥n donne `~` en AZERTY) et ⌃ des caractères de contrôle. Si l'app ne peut pas lire la lettre (⌃ donne 0x06 pour F), elle se replie sur la position de la touche, comme ⌃⌘F aujourd'hui. `ctrl-C` est accepté et vaut `ctrl-shift-c`.

L'affichage (aide, menus, barre de statut) utilise les symboles du Mac dans l'ordre du Mac, ⌃⌥⇧⌘ : `ctrl-shift-c` s'affiche `⌃⇧C`.

### 4.4 Touches réservées

`esc` et `cmd-q` ne peuvent être ni liés ni retirés, dans aucun contexte. `esc` doit toujours permettre de revenir en arrière (fermer, annuler, démarquer), et ⌘Q de quitter. Les autres raccourcis de macOS (⌘, ⌘H ⌘M ⌘W) restent possibles : celui qui les lie sait ce qu'il fait.

### 4.5 Pas de séquences

Il n'y a pas de séquences de touches libres (`g g`) ni de délai d'attente. Une séquence passe par un menu (section 7) : la première touche ouvre le menu, la seconde y choisit une ligne. Une touche est donc soit une action, soit l'ouverture d'un menu, jamais les deux. Aucune ambiguïté n'est possible.

## 5. Contextes

### 5.1 Liste et priorité

Une touche est cherchée dans le contexte le plus précis actif, puis dans ses parents, jusqu'à `everywhere`.

| Contexte                     | Actif quand                                                                | Parent       |
| ---------------------------- | -------------------------------------------------------------------------- | ------------ |
| `everywhere`                 | toujours, même pendant l'écriture d'une réponse ou dans un panneau         | —            |
| `normal`                     | aucun panneau ouvert, pas de réponse en cours, quel que soit l'écran       | `everywhere` |
| `mail`                       | écran des mails (liste et lecteur)                                         | `normal`     |
| `screen`                     | écrans Contacts, Historique, Tags, Groupes                                 | `normal`     |
| `contacts`, `tags`, `groups` | l'écran du même nom                                                        | `screen`     |
| `menu_navigation`            | un menu est ouvert (section 7)                                             | `everywhere` |
| `picker`                     | un sélecteur est ouvert (`@ f / l t g`, renommage)                         | `line_edit`  |
| `contact_filter`             | la ligne de filtre de Contacts est ouverte                                 | `line_edit`  |
| `line_edit`                  | une ligne de texte a les touches (sélecteur, filtre, sujet, destinataires) | `everywhere` |
| `choice`                     | une question attend sa réponse                                             | `everywhere` |
| `ai_panel`                   | le panneau IA d'un mail ou d'une réponse est ouvert                        | `everywhere` |
| `compose`                    | une réponse est en cours d'écriture                                        | `everywhere` |

Un `"none"` dans un contexte masque aussi l'action de ses parents pour cette touche : la touche est alors sans effet dans ce contexte.

Pendant l'écriture d'une réponse, une ligne (le sujet, une ligne de destinataires) cherche dans `line_edit`, puis `compose`, puis `everywhere` : ⌘V y colle sur une ligne, et ⌘↩ envoie toujours. Cette chaîne est celle de l'app ; la colonne « Parent » du tableau sert à la validation (où une action peut être liée).

### 5.2 Contextes de saisie

Dans `everywhere`, `compose`, `line_edit`, `picker` et `contact_filter`, une touche qui produit un caractère sans ⌃ ni ⌘ (une lettre, un symbole, `space`, ⌥ avec un caractère) est **refusée**, car ce caractère ne pourrait plus être tapé. Sont aussi refusées les touches dont le texte a besoin : dans `everywhere` et `compose`, `enter`, `backspace`, `del`, les flèches, `home`, `end`, `pageup`, `pagedown` sans ⌃ ⌥ ⌘ (et `tab` dans `everywhere` ; dans `compose`, Tab passe d'un champ à l'autre hors du texte) ; dans une ligne, ← → ⌫ ⌦ (section 5.3).

Dans `line_edit`, Shift ajouté à une touche de déplacement étend la sélection. C'est une règle et non une liaison : `alt-left` lié à `line.word_left` donne aussi `alt-shift-left`, qui étend la sélection d'un mot.

### 5.3 Ce qui n'est pas configurable

- les touches de l'éditeur du texte d'une réponse (Tiptap, `edition.md`), qui reçoit toutes les touches que `compose` ne prend pas ;
- les caractères tapés dans une ligne de texte, ainsi que ←, →, ⌫ et ⌦ simples dans une ligne (les déplacements et effacements de base d'un champ macOS) ;
- dans une réponse, le comportement propre aux champs : entrée, `,` et `;` qui valident une adresse, ⌫ qui reprend la dernière adresse, ← → ⌫ dans la ligne des pièces jointes, entrée dans le sujet ;
- les lettres des réponses d'une question (`choice`), affichées avec la question, et les chiffres qui choisissent une ligne dans le panneau IA ;
- `esc` et `cmd-q` (section 4.4) ;
- la souris.

## 6. Actions

Une action a un nom avec un espace de noms (`mail.archive`). Le catalogue fixe pour chaque action les contextes où elle peut être liée ; ailleurs, la lier est une erreur (`compose.send` n'a pas de sens dans `contacts`). Le catalogue fixe aussi son libellé (traduit, dans l'aide) et son groupe dans l'aide.

### 6.1 Catalogue et valeurs par défaut

Ce tableau est l'inventaire des touches d'aujourd'hui. Il devient les valeurs par défaut, et l'implémentation doit d'abord les reproduire exactement.

**`everywhere`**

| Touches | Action | Rôle |
| --- | --- | --- |
| `ctrl-cmd-f` | `window.full_screen` | plein écran, et retour |
| `cmd-+` `cmd-=` | `text.bigger` | texte plus grand (`cmd-=` : `+` demande Shift en AZERTY) |
| `cmd--` | `text.smaller` | texte plus petit |
| `cmd-0` | `text.reset` | taille par défaut |
| `cmd-r` | `app.reload` | recharger (menu Présentation) |
| `cmd-k` | `picker.commands` | palette de commandes du mail affiché ou du brouillon en cours |

**`normal`**

| Touches | Action | Rôle |
| --- | --- | --- |
| `;` | `menu.goto` | menu des dossiers et des écrans |
| `?` | `help.show` | liste des touches |
| `z` | `undo.last` | annuler le dernier déplacement ou la dernière décision |

**`mail`**

| Touches                | Action                      | Rôle                                                                                                                           |
| ---------------------- | --------------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `j` `down`             | `list.down`                 | mail suivant                                                                                                                   |
| `k` `up`               | `list.up`                   | mail précédent                                                                                                                 |
| `J` `shift-down`       | `list.mark_down`            | marquer et descendre                                                                                                           |
| `K` `shift-up`         | `list.mark_up`              | marquer et monter                                                                                                              |
| `cmd-a`                | `list.mark_all`             | marquer toute la liste                                                                                                         |
| `cmd-shift-up`         | `list.mark_to_first`        | marquer du curseur jusqu'au premier mail                                                                                       |
| `cmd-shift-down`       | `list.mark_to_last`         | marquer du curseur jusqu'au dernier mail, même s'il n'est pas encore chargé (`ui.md`, « Liste »)                               |
| `ctrl-d`               | `list.half_page_down`       | demi-page vers le bas                                                                                                          |
| `ctrl-u`               | `list.half_page_up`         | demi-page vers le haut                                                                                                         |
| `ctrl-shift-u` `cmd-up` | `list.first`                | premier mail de la liste                                                                                                       |
| `ctrl-shift-d` `cmd-down` | `list.last`                 | dernier mail de la liste, même s'il n'est pas encore chargé (`ui.md`, « raccourcis »)                                          |
| `ctrl-j`               | `message.next`              | message suivant de la conversation                                                                                             |
| `ctrl-k`               | `message.previous`          | message précédent de la conversation                                                                                           |
| `enter`                | `mail.open`                 | suggestion de l'IA acceptée, brouillon rouvert, ou mail en pleine fenêtre (une colonne)                                        |
| `space`                | `reader.open_or_page_down`  | une colonne, sur la liste : ouvrir ; sinon page suivante                                                                       |
| `ctrl-f`               | `reader.page_down`          | page suivante du mail                                                                                                          |
| `shift-space` `ctrl-b` | `reader.page_up`            | page précédente du mail                                                                                                        |
| `T`                    | `reader.toggle_all`         | citations, signatures, mails repliés                                                                                           |
| `S`                    | `reader.skip_quoted`        | aller au texte après la citation suivante                                                                                      |
| `h`                    | `view.toggle_html`          | texte / HTML du mail affiché (aussi `v` `h`)                                                                                   |
| `i`                    | `view.toggle_remote_images` | mode `images` : images distantes et aperçus des images et PDF joints (aussi `v` `i` ; dans Quarantine, `i` reste `move.inbox`) |
| `l`                    | `picker.links`              | liens du mail                                                                                                                  |
| `ctrl-c`               | `sender.card`               | fiche Contacts, créée si absente                                                                                               |
| `ctrl-y`               | `sender.copy`               | adresse de l'expéditeur copiée                                                                                                 |
| `ctrl-shift-c`         | `sender.mails`              | mails de l'expéditeur                                                                                                          |
| `d`                    | `mail.archive`              | fait (archiver)                                                                                                                |
| `m`                    | `menu.move`                 | menu de déplacement                                                                                                            |
| `backspace` `del`      | `mail.delete`               | supprimer                                                                                                                      |
| `u`                    | `mail.toggle_seen`          | lu / non lu (et mail suivant si un seul mail est sélectionné)                                                                  |
| `U`                    | `mail.mark_seen`            | marquer lu                                                                                                                     |
| `I`                    | `mail.toggle_flag`          | drapeau                                                                                                                        |
| `t`                    | `picker.tag`                | ajouter / retirer un tag                                                                                                       |
| `g`                    | `picker.group`              | ajouter / retirer un groupe                                                                                                    |
| `ctrl-r`               | `mail.rename`               | titre privé de la conversation (`ui.md`, « Titre privé d'une conversation »)                                                   |
| `s`                    | `menu.save`                 | menu d'enregistrement                                                                                                          |
| `cmd-u`                | `mail.unsubscribe`          | se désabonner de la liste                                                                                                      |
| `r`                    | `compose.reply_all`         | répondre à tous                                                                                                                |
| `R`                    | `compose.reply_sender`      | répondre à l'expéditeur seul                                                                                                   |
| `F`                    | `compose.forward`           | transférer                                                                                                                     |
| `c`                    | `compose.new`               | nouveau mail                                                                                                                   |
| `a`                    | `ai.menu`                   | menu IA du mail ou de la liste                                                                                                 |
| `/`                    | `picker.search`             | chercher partout                                                                                                               |
| `f`                    | `picker.attributes`         | filtrer par attributs                                                                                                          |
| `@`                    | `picker.accounts`           | aller à un compte                                                                                                              |
| `v`                    | `menu.view`                 | menu d'affichage                                                                                                               |

`esc` (`mail.back`) garde sa cascade (`ui.md`) et n'est pas configurable.

**Quarantine** : les cibles en une touche, sans `m` (`ui.md`, « Quarantine »). Ce n'est plus un contexte du fichier (décembre 2026) : chaque cible y a **la touche de son dossier dans `[menu.goto]`**, dans l'ordre des dossiers (`[folder_order]`), celui de la barre de statut et de l'aide (par défaut `i` Inbox, `n` Newsletter, `p` Paperwork, `d` Deleted, `x` Junk, `b` Banned). Les cibles sont celles que le cœur permet depuis Quarantine (`move_targets`). Ces touches passent avant celles de `mail` tant qu'un dossier Quarantine est listé (`d` y supprime au lieu d'archiver). Une table `[quarantine]` d'un fichier antérieur est ignorée, sans avertissement. L'app reçoit ces touches comme un contexte `quarantine` de `keymap_get`, dérivé par le cœur.

Les actions refusées en Quarantine sont une propriété du catalogue, **pas des touches** : `mail.toggle_seen`, `mail.mark_seen`, `picker.tag`, `picker.group`, `compose.reply_all`, `compose.reply_sender`, `compose.forward` et `menu.save` y disent pourquoi elles ne font rien, quelle que soit leur touche. `menu.move` y rappelle les touches des cibles. `mail.rename` y reste permis : le titre privé ne change aucun mail.

**`screen`**

| Touches     | Action                                                                                                                |
| ----------- | --------------------------------------------------------------------------------------------------------------------- |
| `j` `down`  | `screen.down`                                                                                                         |
| `k` `up`    | `screen.up`                                                                                                           |
| `ctrl-d`    | `screen.half_page_down` (demi-page vers le bas)                                                                       |
| `ctrl-u`    | `screen.half_page_up` (demi-page vers le haut)                                                                        |
| `ctrl-shift-u` `cmd-up` | `screen.first` (première ligne) |
| `ctrl-shift-d` `cmd-down` | `screen.last` (dernière ligne) |
| `enter` `l` | `screen.open` (mails du contact, du tag ou du groupe ; dans l'historique, le mail de la ligne, ou le détail d'un lot) |

**`history`** : `u` `history.toggle_read` (affiche ou masque les mails marqués comme lus), `f` `history.filter_source` (ne garde que les actions de moi, de NiceMailer, du terminal ou d'un agent IA).

**`files`** (écran Files, `fichiers.md`) : `enter` `files.save` (enregistrer dans Téléchargements), `cmd-enter` `files.save_open` (enregistrer et ouvrir), `o` `files.open_mail` (aller au mail qui porte le fichier), `space` `files.preview` (aperçu Quick Look), `/` `files.filter_name` (filtrer sur le nom du fichier), `J` `shift-down` `files.mark_down` et `K` `shift-up` `files.mark_up` (marquer en avançant), `cmd-shift-up` `files.mark_to_first` et `cmd-shift-down` `files.mark_to_last` (marquer jusqu'au premier ou au dernier fichier), `s` `menu.save` (menu d'enregistrement : sur Files, ses lignes sont celles des fichiers, section 7). La navigation (`j` `k` `ctrl-d` `ctrl-u`) vient de `screen`.

**`contacts`** : `/` `contacts.filter`, `m` `contacts.decide_address`, `M` `contacts.decide_domain`, `o` `contacts.sender_kind`.

**`tags`, `groups`** : `r` `label.rename`, `d` `label.delete`.

**`menu_navigation`** : `down` `menu.next`, `up` `menu.previous`, `enter` `menu.choose`, `cmd-enter` `menu.choose_alt` (seconde action d'une ligne, par exemple enregistrer puis ouvrir).

**`picker`** : `down` `ctrl-n` `ctrl-j` `picker.next`, `up` `ctrl-p` `ctrl-k` `picker.previous`, `enter` `picker.choose`, `cmd-enter` `picker.choose_alt`.

**`contact_filter`** : `enter` `contact_filter.close` (ferme la ligne et garde le filtre).

**`line_edit`** : `ctrl-a` `cmd-left` `home` `line.start`, `ctrl-e` `cmd-right` `end` `line.end`, `alt-left` `line.word_left`, `alt-right` `line.word_right`, `alt-backspace` `line.delete_word`, `cmd-backspace` `line.delete_to_start`, `cmd-a` `line.select_all`, `cmd-c` `line.copy`, `cmd-x` `line.cut`, `cmd-v` `line.paste`.

**`choice`** : `down` `choice.next`, `up` `choice.previous`, `enter` `choice.choose`.

**`ai_panel`** : `y` `ai.accept`, `n` `ai.refuse`, `c` `ai.copy`, `enter` `ai.confirm`, `cmd-enter` `ai.open`, `down` `ai.next`, `up` `ai.previous`.

**`compose`**

| Touches           | Action                   | Rôle                                              |
| ----------------- | ------------------------ | ------------------------------------------------- |
| `cmd-enter`       | `compose.send`           | envoyer                                           |
| `cmd-shift-enter` | `compose.file_and_send`  | choisir où va la conversation, puis envoyer       |
| `cmd-esc`         | `compose.abandon`        | abandonner le brouillon (ouvert, ou sous le curseur du lecteur) |
| `ctrl-i`          | `ai.compose_menu`        | menu IA de la réponse                             |
| `cmd-shift-t`     | `compose.toggle_plain`   | texte seul ↔ mis en forme                         |
| `cmd-shift-a`     | `compose.attach`         | joindre des fichiers                              |
| `cmd-alt-f`       | `compose.from`           | adresse et compte d'envoi                         |
| `cmd-alt-r`       | `compose.filing`         | rangement après l'envoi, sans envoyer             |
| `cmd-alt-b`       | `compose.bcc`            | ligne Cci                                         |
| `tab`             | `compose.next_field`     | champ suivant (hors texte)                        |
| `shift-tab`       | `compose.previous_field` | champ précédent (hors texte)                      |
| `cmd-v`           | `compose.paste`          | fichiers du Finder joints, sinon collage du texte |
| `cmd-alt-shift-v` | `compose.paste_plain`    | coller le texte seul                              |

Les lignes des tableaux de cette section et le fichier des valeurs par défaut doivent rester identiques. Un test le vérifie (section 11).

## 7. Menus

Un menu est une table `[menu.<nom>]` : ses clés sont les secondes touches, ses valeurs des actions. Une action `menu.<nom>` l'ouvre, depuis n'importe quelle touche. Le menu affiche ses lignes avec le libellé de chaque action, dans l'ordre du fichier des valeurs par défaut, puis dans celui du fichier de l'utilisateur.

**Une ligne par action** : dans un menu, une touche donnée à une action **remplace** la touche par défaut de cette action, et la ligne garde la place de l'action quelle que soit sa touche (avec `c = "goto.deleted"` et `C = "goto.contacts"`, Contacts reste parmi les écrans). `f = "goto.todo"` dans `[menu.goto]` met `f` sur la ligne de Todo (et dans le menu de déplacement), et `t` ne va plus dans Todo. Une touche déjà présente dans le menu prend la nouvelle action (`b = "goto.drafts"` prend le `b` de Banned, qui reste sans touche) ; `"none"` retire une ligne ; une action absente du menu s'ajoute à la fin. Dans un contexte au contraire, une action peut avoir plusieurs touches (`j` et `down`) : la nouvelle touche s'ajoute à celle par défaut, qui continue de marcher (`"none"` la retire), mais c'est elle que l'aide, la barre de statut et les cibles de la Quarantaine affichent.

Menus fournis :

- **`menu.move`** : pas de table à lui. Chaque dossier y a **la touche qu'il a dans `[menu.goto]`** (`;t` va dans Todo, `mt` y déplace), dans l'ordre de `;` : par défaut `i` `move.inbox`, `t` `move.todo`, `w` `move.waiting`, `a` `move.archive`, `n` `move.newsletter`, `p` `move.paperwork`, `q` `move.quarantine`, `d` `move.deleted`, `x` `move.junk`, `b` `move.banned`. Le menu ne montre que les cibles permises depuis le dossier du mail (`move_targets`, `dossiers.md`). Une cible permise sans touche dans `;` n'apparaît pas. Une table `[menu.move]` (format antérieur à décembre 2026) est ignorée, sans avertissement : l'utilisateur veut la même touche partout, la mémoire des doigts ne s'apprend qu'une fois.
- **`menu.goto`** :
  - les dossiers : `i` `goto.inbox`, `t` `goto.todo`, `w` `goto.waiting`, `o` `goto.work`, `a` `goto.archive`, `n` `goto.newsletter`, `p` `goto.paperwork`, `s` `goto.sent`, `r` `goto.drafts`, `m` `goto.all_mail`, `q` `goto.quarantine`, `d` `goto.deleted`, `x` `goto.junk`, `b` `goto.banned`, `e` `goto.everything` ;
  - les écrans : `c` `goto.contacts`, `T` `goto.tags`, `g` `goto.groups`, `F` `goto.files` (dernier du bloc, `fichiers.md`), `h` `goto.history` (à part, après).

  Le menu garde ses blocs (`ui.md`). Un dossier absent de la vue n'apparaît pas. La colonne des dossiers affiche la touche de `goto.<rôle>`.
- **`menu.save`** : `c` `save.clipboard`, `e` `save.eml`, `t` `save.text`, `T` `save.text_open`, `m` `save.markdown`, `M` `save.markdown_open`, `a` `save.attachments`, `g` `save.attachments_no_graphics`, `p` `save.pdf`, `P` `save.pdf_open`, `i` `save.pdf_evidence`, `I` `save.pdf_evidence_open`. Sur l'écran Files, ses lignes sont à la place `f` `files.save_all` (tous les fichiers sélectionnés) et `z` `files.save_zip` (les fichiers sélectionnés en un seul zip) (`fichiers.md`, section 7) ; les lignes de la liste de mails n'y apparaissent pas, et réciproquement. Une action et sa variante `_open` forment une ligne : la variante est le `menu.choose_alt` de la ligne, et sa touche s'affiche à droite (« T : et ouvrir »). Chaque ligne commence par une majuscule (« Dans le presse-papiers », « En PDF » ; novembre 2026, `ui.md`).
- **`menu.view`**, en quatre blocs séparés par un espace (novembre 2026) : le mail affiché, `h` `view.toggle_html`, `i` `view.toggle_remote_images` ; les colonnes, `1` `view.one_column`, `2` `view.two_columns`, `3` `view.three_columns` ; la présentation, `t` `view.choose_theme` (le sélecteur des thèmes, `themes.md`, section 9), `p` `view.choose_palette` (le sélecteur des palettes de couleurs), `l` `view.toggle_list_layout` (la liste sur une ligne par mail, en colonnes, ou sur trois, `ui.md`, « Liste »), `r` `view.reset_columns_width` (remettre la largeur standard de la colonne de liste : un tiers en liste trois lignes, la moitié en une ligne ; la ligne n'apparaît que si la largeur actuelle est différente de cette largeur standard, choisir la ligne ne changerait rien sinon), `?` `view.toggle_key_hints` (afficher ou masquer le rappel des touches dans les blocs de la barre, décembre 2026 : la ligne dit ce qu'elle fera, « Masquer les touches » quand elles sont affichées, « Afficher les touches » sinon ; « touches » plutôt que « raccourcis », ce sont des touches seules ; le thème décide tant que l'utilisateur n'a rien choisi, `window.key_hints` de `themes.md`, puis le choix est retenu, comme la présentation de la liste, et vaut pour tous les thèmes) ; le tri, `c` `view.sort_received`, `m` `view.sort_modified` ; sur l'écran Files, ce bloc liste les cinq colonnes à la place : `d` `files.sort_date`, `n` `files.sort_name`, `e` `files.sort_sender`, `z` `files.sort_size`, `k` `files.sort_kind` (`fichiers.md`, section 5). Le bloc est celui de l'action, pas de sa place : un `keymap.toml` qui réordonne le menu garde un espace là où le bloc change. Comme dans `menu.save`, chaque ligne de `menu.view` commence par une majuscule (« Texte / HTML », « Thème… » ; novembre 2026, `ui.md`) ; l'aide garde la minuscule.

Les actions `move.*` et `goto.*` peuvent aussi être liées directement, hors menu : `I = "goto.inbox"` dans `[mail]`.

**Menus de l'utilisateur** : une table `[menu.<nom>]` dont le nom n'est pas fourni crée un menu. Il s'ouvre par `menu.<nom>`, n'a pas de bloc dans la barre de statut, s'affiche comme les autres menus avec `<nom>` pour titre, et apparaît dans l'aide sous la touche qui l'ouvre. Un menu de l'utilisateur sans ligne, ou qu'aucune touche n'ouvre, est une erreur. Dans un menu, une action `menu.*` n'est pas permise : il n'y a pas de menus imbriqués.

**Ouverture masquée** : lier ailleurs la touche qui ouvrait un menu fourni (`m = "mail.archive"`) sans redonner une touche à `menu.move` laisse le menu inaccessible au clavier. C'est un **avertissement** et non une erreur : le bloc de la barre de statut l'ouvre encore au clic.

## 8. Exemple

```toml
version = 1

[mail]
e = "mail.archive"       # archive with e, as in Gmail
d = "none"               # d no longer archives
"#" = "mail.delete"
I = "goto.inbox"         # straight to the Inbox, without `;`
space = "menu.mine"

[menu.mine]
a = "save.attachments"
p = "save.pdf_open"

[compose]
"cmd-shift-s" = "compose.file_and_send"
```

## 9. Contrat et CLI

- **`keymap_get`** renvoie la keymap résolue : pour chaque contexte et chaque menu, la liste `{touche, action}` en notation canonique (valeurs par défaut et fichier fusionnés, `"none"` appliqués), plus les avertissements.
- **`keymap_set`** (décembre 2026, section 12.9) : applique une liste de changements à `keymap.toml`, ligne à ligne, et rend la keymap obtenue, les touches qu'une autre action a perdues et les changements qui annulent l'opération. Elle est utilisée par l'onglet Réglages > Raccourcis et par `nicemailer keymap add|remove|reset`.
- **Événement `KeymapChanged`**, émis quand une nouvelle keymap valide est appliquée. Un fichier refusé émet `ConfigError` (section 3).
- **CLI** :
  - `nicemailer keymap defaults` : le fichier complet des valeurs par défaut, commenté ;
  - `nicemailer keymap check [fichier]` : valide sans appliquer, avec le statut 1 si le fichier est refusé et les avertissements affichés ;
  - `nicemailer keymap show [--json]` : la keymap effective, par contexte ; avec `--defaults`, les valeurs par défaut seules (`--defaults --json` écrit le JSON embarqué par l'app) ;
  - `nicemailer keymap add <table> <action> <touche>`, `nicemailer keymap remove <table> <action> <touche>`, `nicemailer keymap reset <table> <action>` (décembre 2026, section 12.9) : les changements de l'onglet Raccourcis, depuis le terminal. `<table>` est un contexte (`mail`) ou un menu (`menu.save`). La commande affiche les touches perdues par une autre action ;
  - `nicemailer config path` liste aussi `keymap.toml`.

L'app embarque les valeurs par défaut résolues (un JSON produit par le noyau). Elles servent à `FakeCore` dans les tests et de repli tant que le noyau n'a pas répondu. Un test du noyau vérifie que ce JSON est à jour.

## 10. Affichage des touches

Tout ce qui montre une touche la prend dans la keymap effective :

- l'aide `?`, dont les groupes et les libellés viennent du catalogue. Une action à plusieurs touches les montre toutes ; une action sans touche n'apparaît pas ;
- les blocs de la barre de statut (`ui.md`, « Thème geek ») et les cibles de Quarantine ;
- les lignes des menus et leurs indications (« T : et ouvrir ») ;
- la colonne des dossiers ;
- la barre de menus de macOS (Présentation : Recharger, taille du texte) ;
- les textes d'aide des sélecteurs, des écrans, du panneau IA et de la réponse qui citent une touche ; une action sans touche y est nommée par son nom (`compose.toggle_plain`) ;
- le message « Pas de commande x ».

Les touches citées dans `ui.md` et `docs/` sont celles par défaut ; `docs/keymap.md` le rappelle.

## 11. Tests exigés

- **Notation** : lecture et affichage aller-retour de chaque forme ; équivalences (`shift-j` et `J`, `ctrl-C` et `ctrl-shift-c`, ordre des modificateurs) ; refus des formes invalides avec leur ligne.
- **Conversion d'un événement clavier** : QWERTY et AZERTY, caractères de contrôle avec ⌃, ⌥ qui produit un caractère, Shift sur `space` et sur les flèches.
- **Résolution** : priorité des contextes, `"none"` qui masque un parent, menus de l'utilisateur, avertissement d'ouverture masquée.
- **Refus** : chaque cas de la section 3, dont `esc` et `cmd-q`, une touche de caractère dans un contexte de saisie, une action hors de ses contextes, un menu vide ; la keymap précédente est gardée et `config.toml` reste appliqué.
- **Fichier** : créé commenté au démarrage ; il donne exactement les valeurs par défaut ; décommenter n'importe quelle ligne donne un fichier valide ; il est rechargé à chaud.
- **Cohérence** : chaque action du catalogue Rust a son traitement dans l'app et inversement ; le fichier des valeurs par défaut reprend la section 6.1 ; le JSON embarqué est à jour.
- **Sans changement de comportement** : tous les tests et scénarios UI existants passent avec les valeurs par défaut.
- **App** : un scénario UI avec une keymap de test (`e` archive, `d` retiré, une touche dans un menu de l'utilisateur) vérifie l'action, l'aide et la barre de statut.
- **Onglet Raccourcis** : section 12.10.

## 12. Réglages > Raccourcis

Implémenté le 9 décembre 2026. L'onglet **Raccourcis** des Préférences (⌘,) change les touches sans ouvrir `keymap.toml`. Il vient après Dossiers et a pour icône `keyboard`. Comme l'onglet Dossiers (`ui.md`, « Préférences »), il n'écrit rien lui-même : chaque changement passe par le noyau (`keymap_set`), qui écrit le fichier ligne à ligne. Les règles des sections 3 à 7 s'appliquent sans exception : l'onglet ne permet rien que le fichier refuserait.

### 12.1 Ce que l'onglet modifie, et ce qu'il laisse au fichier

- **Toutes les touches des contextes** (section 5.1), y compris dans les contextes de saisie (`compose`, `line_edit`, `picker`, `contact_filter`), avec leurs refus (section 5.2).
- **Les secondes touches des menus `s` (`menu.save`) et `v` (`menu.view`)**, ainsi que la touche qui ouvre chacun des quatre menus fournis.
- **Il ne modifie pas** :
  - les touches des dossiers et des écrans dans `;` (`[menu.goto]`), qui valent aussi dans `m` et en Quarantaine : elles se règlent dans Réglages > Dossiers (`ui.md`, « Onglet Dossiers »). L'onglet les montre en lecture seule, avec un lien vers Dossiers, pour qu'une même touche ne se modifie qu'à un seul endroit ;
  - les menus de l'utilisateur (section 7) : ni création, ni rangée, ni touche d'ouverture. L'onglet les montre en lecture seule, avec « Ouvrir keymap.toml » ;
  - la touche d'une action dans un contexte enfant de ses touches par défaut (`I = "goto.inbox"` dans `[mail]`). L'onglet montre ces lignes et permet de les retirer, mais pas d'en créer (section 12.6) ;
  - l'ordre des touches d'une action, qui décide de celle que l'aide affiche (section 12.2).

**Lignes de l'onglet.** Une ligne est une action dans une table où elle a des touches par défaut. Une action qui en a dans plusieurs tables y a une ligne par table, chacune nommée par son contexte : `menu.save` a une ligne « écran des mails » (`[mail]`) et une ligne « écran Fichiers » (`[files]`), de même que `menu.view` et `picker.attributes`. Ce n'est donc pas la portée du catalogue (`normal` pour ces trois actions) : une touche ajoutée va dans la table de la ligne. Les actions qui n'ont de touche que dans un menu (`save.*`, `view.*`, `files.sort_*`, `files.save_*`, `goto.*`, `move.*`) n'ont de ligne que dans la section de leur menu (section 12.5).

### 12.2 Présentation

Une liste unique, en sections, avec au-dessus un champ de recherche et un interrupteur « Modifiés seulement » (section 12.7).

**Sections**, dans cet ordre. Les huit premières sont celles de l'aide (`?`), complétées des actions que l'aide ne montre pas :

| Section | Actions |
| --- | --- |
| Menus de la barre | `picker.accounts`, `menu.goto`, `picker.attributes` (mails, Fichiers), `menu.view` (mails, Fichiers), `menu.move`, `menu.save` (mails, Fichiers), `ai.menu`, `help.show` |
| Naviguer | `list.down`, `list.up`, `list.half_page_down`, `list.half_page_up`, `list.first`, `list.last`, `message.next`, `message.previous` |
| Lire | `mail.open`, `reader.open_or_page_down`, `reader.page_down`, `reader.page_up`, `reader.toggle_all`, `reader.skip_quoted`, `view.toggle_html`, `view.toggle_remote_images`, `picker.links`, `sender.card`, `sender.copy` |
| Sélectionner | `list.mark_down`, `list.mark_up`, `list.mark_to_first`, `list.mark_to_last`, `list.mark_all` |
| Agir sur les mails | `mail.archive`, `mail.delete`, `mail.toggle_seen`, `mail.mark_seen`, `mail.toggle_flag`, `picker.tag`, `picker.group`, `mail.rename`, `undo.last`, `mail.unsubscribe` |
| Écrire | `compose.reply_all`, `compose.reply_sender`, `compose.forward`, `compose.new` |
| Chercher | `picker.search`, `sender.mails` |
| Fenêtre | `window.full_screen`, `text.bigger`, `text.smaller`, `text.reset`, `app.reload` |
| Écrans | `screen.*`, `label.rename`, `label.delete`, `contacts.*`, `history.*` |
| Fichiers | les actions de `[files]` |
| Dans une réponse | les actions de `[compose]`, dont `ai.compose_menu` |
| Panneau IA | les actions de `[ai_panel]` |
| Menus, sélecteurs et questions | `menu.next`, `menu.previous`, `menu.choose`, `menu.choose_alt`, `picker.*` de `[picker]`, `choice.*` |
| Lignes de texte | `line.*`, `contact_filter.close` |
| Menu Aller à (`;`) | lecture seule (section 12.5) |
| Menu Déplacer (`m`) | lecture seule, cibles de la Quarantaine comprises |
| Menu Enregistrer (`s`) | les rangées du menu, puis celles de l'écran Fichiers |
| Menu Afficher (`v`) | les rangées du menu, dans ses quatre blocs, puis les tris de l'écran Fichiers |
| Vos menus | lecture seule, absente sans menu de l'utilisateur |

Un test vérifie que chaque action du catalogue figure exactement une fois dans ce tableau, ou dans la section de son menu.

**Une ligne** contient :

- le **libellé** de l'action, traduit. Chaque action en a un (les actions des panneaux n'en avaient pas : leur ligne d'aide les nommait autrement). En dessous, en petit et en gris : le **contexte** en clair et le **nom de l'action** (`mail.archive`), que le fichier utilise. Les noms des contextes : Partout (`everywhere`), Tous les écrans (`normal`), Écran des mails (`mail`), Écrans Contacts, Tags, Groupes, Historique et Fichiers (`screen`), Écran Contacts, Écran Tags, Écran Groupes, Écran Historique, Écran Fichiers, Dans un menu (`menu_navigation`), Dans un sélecteur (`picker`), Filtre de Contacts (`contact_filter`), Dans une ligne de texte (`line_edit`), Dans une question (`choice`), Panneau IA (`ai_panel`), Pendant une réponse (`compose`) ;
- les **touches**, en pastilles, avec les symboles du Mac (section 4.3) et dans l'ordre de la keymap en vigueur. La première pastille est celle que l'aide, la barre de statut et les messages affichent ; une infobulle le dit. Une touche qui n'est pas une touche par défaut a la couleur d'accent ;
- un bouton **+**, qui ajoute une touche (section 12.3) ;
- un bouton **Rétablir** (flèche circulaire), visible seulement quand les touches de la ligne diffèrent de celles par défaut (section 12.8).

Une **action sans touche** a une ligne en orange : « Aucune touche : l'action n'est plus dans l'aide ». Pour une action qui ouvre un menu fourni, le message est « Aucune touche : ce menu ne s'ouvre plus qu'au clic sur son bloc » (section 7, « Ouverture masquée »).

### 12.3 Capturer une touche

- **+** sur une ligne crée une pastille « Tapez une touche… ». Un clic sur une pastille la remplace par la touche capturée, en un seul changement.
- La touche suivante est prise telle quelle, avec ses modificateurs, et épelée comme l'app l'épelle (`KeyChord`, section 4). Elle n'agit pas : ni ⌘R, ni ⌘,, ni ⌘W, ni une touche du thème. Une pression sur un modificateur seul n'est pas une touche ; la capture attend.
- **Échap** abandonne la capture. Elle ne peut donc pas être capturée, ce qui correspond à sa règle (section 4.4). **⌘Q** quitte toujours l'app, même pendant une capture.
- Un clic hors de la pastille, ou une perte du focus de la fenêtre, abandonne aussi la capture.
- **Une touche refusée** n'est pas écrite. La raison s'affiche en rouge sous la ligne, jusqu'au prochain changement, avec le texte du noyau traduit : touche réservée, touche qui tape un caractère là où l'on écrit, touche dont l'éditeur a besoin, touche que l'action a déjà. Le refus vient du noyau (`keymap_set`) : la règle n'existe qu'à un seul endroit.
- Dans une ligne de texte, ajouter une touche à `line.start`, `line.end`, `line.word_left` ou `line.word_right` donne aussi sa variante avec Shift, qui sélectionne (section 5.2). L'infobulle de la pastille le dit.
- **×** sur une pastille retire la touche : la ligne de l'utilisateur est supprimée, ou bien la touche par défaut reçoit `"none"`.

### 12.4 Conflits

Le fichier ne permet pas deux actions sur une même touche d'une même table (section 2). L'onglet donne donc **la touche à la nouvelle action**, et le dit :

- **Même table** : l'ancienne action perd la touche. Une ligne d'avis en bas de l'onglet, au-dessus de la liste, l'annonce : « `d` n'archive plus (écran des mails) », avec **Annuler**. L'avis reste jusqu'au changement suivant. Si l'ancienne action se retrouve sans touche, sa ligne passe en orange (section 12.2).
- **Une table parente a la touche** (`?` ajouté à `contacts.filter` dans `[contacts]`) : la touche est prise dans cette table seulement, et masque celle du parent là (section 5.1). Avis : « `?` n'affiche plus l'aide sur l'écran Contacts ».
- **Une table enfant a la touche** (`d` ajouté à `help.show` dans `[normal]`, alors que `d` archive dans `[mail]`) : l'enfant garde sa touche, et la nouvelle ne marchera pas là. Avis en orange, sans changement de l'enfant : « `d` garde son action sur l'écran des mails ».
- **Une touche d'un dossier en Quarantaine** (la touche d'une cible dans `;`, prise en Quarantaine avant `[mail]`) : avis en orange, comme dans l'onglet Dossiers : « En Quarantaine, `t` déplace dans Todo ».
- **Annuler** remet le fichier tel qu'il était avant le changement, au caractère près (`restore`, section 12.9). Si le fichier a changé entre-temps (édition à la main, onglet Dossiers), l'annulation est refusée et le dit : elle effacerait ce changement.

### 12.5 Menus et raccourcis en deux touches

Une rangée de menu est un raccourci en deux touches, mais la première touche appartient au menu, pas à l'action : `s` ouvre `menu.save`, `T` y choisit `save.text_open`. L'onglet garde cette séparation :

- **La touche qui ouvre le menu** se modifie dans sa ligne, dans « Menus de la barre », comme toute action d'un contexte.
- **La seconde touche** se modifie dans la section du menu. Chaque rangée y affiche la suite complète, la touche d'ouverture en gris et la seconde touche en pastille : « `s` `T` ». Changer la touche d'ouverture met à jour toutes les rangées. Une rangée de l'écran Fichiers (`files.save_all`, `files.sort_name`) affiche la touche d'ouverture de `[files]`. Si le menu n'a pas de touche d'ouverture, la rangée affiche « — » à sa place.
- **Une seule touche par rangée** (section 7, « Une ligne par action ») : pas de bouton +. Un clic remplace la touche, et × retire la rangée du menu (`"none"`). Une touche déjà prise dans le menu passe à la nouvelle rangée, avec un avis et Annuler (section 12.4) ; l'ancienne rangée se retrouve sans touche et disparaît du menu.
- Dans `menu.save`, une action et sa variante `_open` sont deux lignes de la section (« En texte », « En texte, et ouvrir »), même si le menu les montre en une rangée : chacune a sa touche.
- **Aller à (`;`) et Déplacer (`m`)** : les rangées en lecture seule (dossiers, écrans, cibles de la Quarantaine sans `m`), avec un lien « Modifier dans Dossiers » qui ouvre l'onglet Dossiers. La touche d'ouverture `;` ou `m` se modifie ici, dans sa ligne.
- **Vos menus** : chaque menu de l'utilisateur, sa touche d'ouverture et ses rangées, en lecture seule, avec « Ouvrir keymap.toml ».

### 12.6 Lignes du fichier que l'onglet ne crée pas

Une touche donnée à la main dans une autre table que celles de la ligne (`I = "goto.inbox"` dans `[mail]`, `X = "move.todo"`) apparaît dans la ligne de l'action, ou dans sa rangée de menu pour `goto.*` et `move.*`. Sa pastille porte une petite marque, et une infobulle dit « Dans [mail], depuis keymap.toml ». × la retire ; elle ne se remplace pas. Une touche donnée à un menu de l'utilisateur apparaît dans « Vos menus ». Ainsi, l'onglet montre toujours toutes les touches en vigueur, même celles qu'il ne sait pas écrire.

### 12.7 Recherche et filtre

- **Le champ de recherche** (⌘F dans l'onglet) filtre les lignes sur le libellé, le nom de l'action, le nom du contexte ou la touche. Une touche peut s'écrire comme dans le fichier (`cmd-shift-t`) ou avec les symboles (`⇧⌘T`). Les sections vides sont masquées.
- **Chercher une touche** : un bouton au bout du champ capture une touche, comme en section 12.3, et ne garde que les lignes qui l'utilisent, dans tous les contextes. C'est la réponse à « qu'est-ce qui utilise déjà ⌃D ? ».
- **Modifiés seulement** : ne garde que les lignes dont les touches diffèrent de celles par défaut, y compris celles qui ont perdu une touche au profit d'une autre action.

### 12.8 Rétablir une ligne

**Rétablir** redonne à la ligne exactement ses touches par défaut, en un seul changement : les lignes de la table qui nomment l'action sont retirées, les `"none"` sur ses touches par défaut aussi, et une touche par défaut qu'une autre action avait prise lui revient. L'autre action perd alors cette touche, avec un avis et Annuler (section 12.4). Les lignes du fichier venues d'une autre table (section 12.6) ne sont pas touchées. Il n'y a pas de « Tout rétablir » : supprimer `keymap.toml` le fait, et le noyau le recrée commenté au démarrage suivant.

### 12.9 Écriture et contrat

- **Chaque changement est écrit tout de suite**, sans bouton « Enregistrer » : capture, ×, Rétablir, Annuler. Le noyau applique les changements (`keymap_set`), écrit le fichier, le relit, et l'app reçoit `KeymapChanged` comme pour une édition à la main.
- **`keymap_set`** reçoit une liste de changements, appliqués ensemble ou pas du tout :
  - `add {table, action, key}` : une touche de plus pour l'action, dans un contexte ;
  - `remove {table, action, key}` : retire une touche, d'un contexte ou d'un menu ;
  - `set_menu_key {menu, action, key}` : la seconde touche d'une rangée de `menu.save` ou `menu.view` ;
  - `reset {table, action}` : section 12.8 ;
  - `restore {text, expected}` : réservé à Annuler, seul dans son appel. Il réécrit `text`, le fichier d'avant, si le fichier est encore celui dont `expected` est l'empreinte, et le refuse sinon. Il n'a pas de commande CLI.

  Elle renvoie la keymap obtenue (`KeymapView`), les touches qu'une autre action a perdues (`{table, key, action}`, pour les avis) et l'annulation : le texte d'avant et l'empreinte du texte écrit, à renvoyer tels quels dans un `restore`. Des changements inverses ne suffisaient pas : une ligne retirée puis remise ne revient ni à sa place ni avec son commentaire. Une table autre que celles des lignes de l'action (section 12.1), un menu autre que `save` ou `view`, ou un fichier refusé donnent une erreur, sans rien écrire. Un remplacement (clic sur une pastille) est un `remove` suivi d'un `add`, en un seul appel.
- **Le fichier est écrit comme par l'onglet Dossiers** (`folder_settings.rs`) : il est relu avant chaque écriture et écrit de façon atomique, les commentaires de l'utilisateur sont gardés, et une ligne revenue au défaut redevient la ligne commentée du fichier créé (`# d = "mail.archive"   # done (archive)`). Une ligne nouvelle prend la place de la ligne commentée de la même touche, sinon elle va à la fin de sa table. Une table absente est créée, à sa place dans l'ordre des valeurs par défaut. Un fichier absent est d'abord créé depuis le gabarit (section 3). Le résultat est validé avant d'être écrit : un changement qui rendrait le fichier invalide est refusé avec la raison, et le fichier n'est pas modifié.
- **Fichier refusé** (une faute faite à la main) : l'onglet montre les touches en vigueur, grisées et non modifiables, avec en haut l'erreur et sa ligne, ainsi que « Ouvrir keymap.toml » et « Afficher dans le Finder ». Il redevient modifiable dès que le fichier est corrigé (`KeymapChanged`). Un avertissement (action inconnue, menu non ouvert) ne bloque pas : il s'affiche en orange au même endroit.
- **Édition à la main pendant que l'onglet est ouvert** : l'onglet suit `KeymapChanged`. Une capture en cours est abandonnée si sa ligne disparaît.

### 12.10 Tests exigés

- **Noyau** : chaque changement de `keymap_set` sur un fichier vide, sur le fichier créé (lignes commentées) et sur un fichier écrit à la main avec ses commentaires. Pour chacun, la sortie attendue au caractère près, la keymap obtenue, les touches perdues et le fait que l'annulation redonne le texte de départ. Refus : touche réservée, touche de saisie, touche de l'éditeur, table hors des lignes de l'action, menu non modifiable, fichier refusé, résultat invalide. Dans chaque cas, le fichier reste intact. Rétablir avec une touche reprise à une autre action.
- **Contrat** : `crates/nm-daemon/tests/keymap_rpc.rs` appelle `keymap_set` et reçoit `KeymapChanged`. La CLI `keymap add|remove|reset` est testée de bout en bout.
- **App, unitaires** : les lignes et sections construites depuis une `Keymap` (chaque action une fois, lignes par table, pastilles dans l'ordre, marque des lignes de la section 12.6, suite complète dans les menus) ; les avis de conflit ; la recherche et « Modifiés seulement » ; le libellé traduit de chaque action, en anglais et en français, jamais égal à son nom ; la capture avec `FakeCore`.
- **App, scénario UI** (`keymap-settings.uiscript`) : ajouter `e` à l'archivage, puis vérifier l'action dans la liste ; prendre une touche déjà utilisée et annuler ; retirer une touche par défaut ; changer `T` dans `s` et vérifier le menu ; changer la touche d'ouverture de `s` et vérifier la suite complète ; une touche refusée dans `compose` ; Rétablir ; un fichier refusé qui grise l'onglet.
