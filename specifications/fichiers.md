# Écran Files (pièces jointes)

Rédigé le 26 novembre 2026. L'écran Files liste les pièces jointes des mails, pour retrouver un document sans savoir dans quel mail il est arrivé. Il est commun aux trois thèmes (`ui.md`, « Un thème est une présentation ») : mêmes touches, même contenu, seul l'habillage change.

## 1. Accès

- `;F` (majuscule, comme `;T` pour Tags : `f` reste libre pour un futur dossier). Dans le menu `;` et la colonne des dossiers (`v3`), la ligne « Files » est la dernière du bloc Contacts, Tags, Groups ; History reste à part, après.
- Libellé localisé : « Files » en anglais, « Fichiers » en français (String Catalog).
- Le bloc dossier de la barre de statut affiche « Files » pendant qu'on est sur l'écran.

## 2. Périmètre : la sélection de la liste de mails

**À l'entrée, l'écran reprend ce que montre la liste de mails** de la fenêtre et le fige :
- la vue (« all » ou un compte) et le dossier, le dossier virtuel (Work, All Mail, Everything), ou la liste d'un tag, d'un groupe ou d'un contact ;
- la recherche (`/`) et les attributs (`f`).

Ne sont pas repris : le tri de la liste (l'écran a le sien, section 5) et les mails marqués (`J`/`K`). Les marques sont ignorées : on ouvre Files pour chercher, pas pour agir sur des mails marqués.

**Pastilles.** Le périmètre s'affiche dans la barre de statut sous forme de pastilles, comme les attributs : d'abord le dossier (« Archive »), le tag, le groupe ou le contact listé, puis la recherche et les attributs. Un clic sur une pastille (ou son `×`) la retire et élargit la liste. Retirer la pastille du dossier fait passer à All Mail de la vue : Everything ferait remonter la corbeille et les indésirables, qu'on ne cherche presque jamais. Pour les y inclure, on choisit Everything avec `;e` avant d'ouvrir Files.

**Figé.** Ce qu'on change sur Files (pastilles retirées, attributs ajoutés, filtre `/`) ne touche pas la liste de mails. Au retour, elle est telle qu'on l'a laissée. À chaque entrée, le périmètre est recalculé à partir de la liste du moment, et le filtre `/` repart vide.

**Attributs sur l'écran.** `f` ouvre le sélecteur d'attributs habituel (`ui.md`, « Sélecteur d'attributs »), avec deux attributs propres à Files en plus :
- **Type…** : une ou plusieurs catégories (section 4, colonne Type), combinées par « ou », voulues ou exclues comme les autres attributs. Pastilles « type : PDF », « hors type : image ».
- **Petites images** : réaffiche les images de moins de 20 Ko (section 3). Pastille « petites images ».
- **Reçus / Envoyés** (ajouté le 27 novembre 2026) : ne garde que les fichiers reçus, ou que ceux que l'utilisateur a envoyés (section 3). Les deux se remplacent l'un l'autre : ensemble, la liste serait vide. Pastilles « reçus », « envoyés ». Ils forment un couple dans le sélecteur, après Type… et Petites images.

**Filtre `/`.** Il filtre sur le nom du fichier : une partie du nom, sans tenir compte de la casse ni des accents. Les accents comptent pour rien sous toutes leurs formes : sur une majuscule (« SIGNÉ »), ou décomposés, une lettre suivie d'un accent combinant, comme le Finder de macOS écrit les noms de fichiers (précisé le 27 novembre 2026 : « final signé.pdf », envoyé depuis un Mac, ne sortait ni avec `/signe` ni avec `/signé`). Entrée ferme la saisie et garde le filtre, affiché en pastille (`/devis ×`), comme sur l'écran Contacts.

## 3. Ce qui est listé

Une ligne par pièce jointe, **seulement pour les messages qui satisfont eux-mêmes les critères** : dossier, De, À, dates mail, texte, tag, groupe… Avec « De : alice », les fichiers joints par Bob dans le même fil n'apparaissent pas. C'est plus fin que la liste de mails, qui retient une conversation dès qu'un de ses messages correspond. Pour un critère qui ne porte que sur la conversation (conversation ou mail seul, Date conversation…, répondu, dernier mot), tous les messages de la conversation retenue y satisfont.

**Fichiers reçus et fichiers envoyés** (ajouté le 27 novembre 2026). Les fichiers des mails de l'utilisateur sont listés quand le périmètre contient ces mails, à côté de ceux qu'il a reçus. Un mail est celui de l'utilisateur selon la règle de la liste de mails (`ui.md`, « Liste », colonne de l'expéditeur) : son expéditeur est une des adresses de la boîte, ou il est dans Sent ou Drafts. Où qu'il soit rangé : une réponse classée avec sa conversation dans Archive reste un envoi. La colonne De / À (section 4) distingue les deux sens, et les attributs Reçus / Envoyés (section 2) filtrent sur le sens.

Le cas d'usage : retrouver ce qu'on a échangé avec quelqu'un. On cherche Helen, puis on affiche les fichiers ; on veut ceux qu'elle a envoyés et ceux qu'on lui a envoyés. Les trois façons de désigner une personne n'ont pas le même sens :
- **Avec…** (`ui.md`, « Sélecteur d'attributs ») : un message de la personne, ou qui lui est adressé (À, Cc). C'est l'attribut des échanges avec quelqu'un : « avec : Helen » liste les deux sens ;
- **De…** garde son sens strict, sur Files comme sur la liste : « de : Helen » ne liste que les fichiers reçus d'elle. Un envoi à Helen n'est pas « de Helen » ;
- la recherche `/` (« Chercher partout ») cherche aussi dans les destinataires, et la liste d'un contact retient les mails de lui et à lui : elles listent déjà les deux sens.

Sont exclus :
- **les images affichées dans le corps HTML** (`cid:`) : même règle que les dalles (`ui.md`, « Pièces jointes »). Une image « intégrée » qu'aucun HTML n'affiche reste listée. Cette règle est appliquée par le noyau, au même endroit que pour `MessageView.attachments`, pour que l'écran et les dalles ne divergent jamais ;
- **les doublons** : un même fichier rejoint à une réponse (même conversation, même nom, même type, même taille), ou le même message présent dans plusieurs dossiers ou plusieurs comptes (même `link_key`), ne donne qu'une ligne. C'est la règle de `s a`. La ligne gardée est **la plus ancienne occurrence listée** : celle du message qui a apporté le fichier, si ce message est lui-même dans la liste. C'est donc à ce message que mène « aller au mail ». Une occurrence plus ancienne qui n'est pas listée (hors du périmètre, ou qui ne satisfait pas les critères) ne cache rien (précisé le 27 novembre 2026) : un fichier qu'on a envoyé puis qu'on reçoit rejoint à la réponse apparaît dans l'Inbox ; avec « De : bob », le fichier que Bob a rejoint apparaît, même si Alice l'avait envoyé avant lui ; la vue d'un seul compte liste ses propres copies ;
- **les petites images** : `image/*` de moins de 20 480 octets (logos, icônes de signature). Une photo ou une capture d'écran reste visible. La même règle écarte les aperçus du mode `images` dans la lecture d'un mail (`ui.md`, « Pièces jointes ») : le noyau la donne avec chaque pièce jointe (`small`), l'app ne garde pas de seuil à elle. L'attribut « petites images » les réaffiche. Tant que des petites images sont cachées, la ligne d'aide de l'écran le dit, avec leur nombre (« 37 petites images masquées · f pour les afficher » ; au-delà de 999, « 999+ »).

Un mail dont le corps n'est pas encore téléchargé n'a pas encore de pièces jointes connues (la table `attachment` se remplit avec le corps). Ses fichiers apparaissent dès que le corps arrive (section 9). Pendant la première synchronisation, la barre de statut dit déjà où elle en est (`ui.md`, « Avancement de la synchronisation »).

## 4. Colonnes

Dans cet ordre, avec une ligne d'en-tête cliquable (section 5) :

| Colonne | Contenu |
|---|---|
| Date | La date de réception du message, au même format que la liste de mails. |
| Nom | Le nom donné par l'expéditeur, coupé au milieu pour garder l'extension, comme les dalles. Sans nom : « sans nom » (localisé) suivi de l'extension déduite du type MIME. |
| De / À | Pour un fichier reçu, l'expéditeur : le nom du contact (`address.name`), comme la colonne De de la liste (`ui.md`, « Sélecteur d'attributs », De…), à défaut l'adresse. Pour un fichier envoyé par l'utilisateur (section 3), une flèche grisée **→** puis le premier destinataire (À avant Cc), nommé de la même façon : « → Helen Martin ». C'est la flèche de la liste de mails, qui écrit « → Alice » quand on a écrit le dernier mail (ajouté le 27 novembre 2026 ; la colonne s'appelait Expéditeur et nommait l'utilisateur pour ses propres mails, ce qui ne disait pas à qui le fichier était parti). Le titre de colonne est « De / À » (« From / To »). |
| Titre du mail | Le sujet du message. |
| Taille | La taille décodée, au format du système (`ByteCountFormatter` : « 1,2 Mo »), alignée à droite. |
| Type | L'icône de la dalle suivie de la catégorie localisée : image, PDF, texte, tableur, présentation, archive, audio, vidéo, code, agenda, contact, mail, fichier. |

**Une seule source pour la catégorie.** La catégorie est calculée aujourd'hui dans l'app (`AttachmentDisplay.swift`). Elle passe dans le noyau (`AttachmentKind`, dans `nm-api`), parce que le filtre Type… s'applique dans la requête paginée : sinon, une page de 200 lignes pourrait n'avoir aucun PDF alors que la suivante en a. L'app garde seulement la correspondance entre la catégorie et le SF Symbol. Les dalles utilisent aussi la catégorie du noyau (`AttachmentView.kind`), et les tests de `AttachmentDisplayTests` passent côté Rust.

**Chaque catégorie a ses extensions** (décembre 2026). L'extension est lue d'abord, puis le type MIME : un fichier envoyé en `application/octet-stream` garde sa catégorie. Jusqu'ici, les documents Word (`.doc`, `.docx`, `.odt`, `.pages`), les images, les sons et les vidéos n'étaient reconnus que par leur type MIME : un `.docx` envoyé en `octet-stream` était un simple fichier, que le filtre Type… ne trouvait pas. Un fichier HTML est un texte, par son nom comme par son type : joint à un mail, c'est une page à lire (un reçu, un article), pas du code. La liste complète est dans `docs/files-screen.md`. La version 21 du schéma recalcule la catégorie des pièces déjà enregistrées.

**Largeur.** Date, Taille et Type gardent leur largeur. Dans une fenêtre étroite, le Titre du mail rétrécit d'abord, puis l'Expéditeur, puis le Nom. Le Nom n'est jamais coupé en dessous de 12 caractères. Une colonne qui aurait moins de 40 points est masquée plutôt que réduite à « … ». Les colonnes tiennent toujours dans la liste : à côté du lecteur (`v2`, `v3`), la liste garde au moins la largeur qu'elles demandent, quitte à rétrécir le lecteur (précisé le 27 novembre 2026 : une ligne plus large que la liste était coupée, et Taille, Type et les icônes de la ligne disparaissaient).

## 5. Tri

Par défaut, par date, du plus récent au plus ancien. On peut aussi trier par nom, De / À, taille ou type :
- **souris** : un clic sur un en-tête trie par cette colonne ; un second clic inverse l'ordre. Une flèche dans l'en-tête montre la colonne et le sens du tri ;
- **clavier** : sur Files, le bloc « tri » du menu `v` (Afficher) liste Date, Nom, De / À, Taille, Type, au lieu de « par réception / par modification ». Choisir le tri actuel inverse son sens.

Le tri par De / À porte sur le nom affiché, sans la flèche : un envoi à Helen se range avec les fichiers reçus de Helen.

Le tri est propre à la fenêtre et dure jusqu'au relancement de l'app. Égalité : par identifiant de la pièce jointe, dans le sens du tri, pour que l'ordre soit stable entre deux pages. Le tri par date départage ainsi les fichiers d'un même mail. Un départage par date pour les autres tris a été écarté (27 novembre 2026) : il obligerait à trier tout un groupe à égalité, par exemple tous les PDF du tri par type, au lieu de parcourir l'index du tri et de s'arrêter après une page (section 9, « Vitesse »).

## 6. Navigation et sélection

Comme la liste de mails (`ui.md`, « raccourcis ») :
- `j`/`k` et les flèches : ligne suivante ou précédente ;
- `ctrl-d`/`ctrl-u` : une demi-page plus bas ou plus haut. Le curseur avance de la moitié des lignes visibles et s'arrête à la première ou à la dernière ligne. Les pages suivantes se chargent avant que le curseur atteigne la fin de ce qui est chargé ;
- `ctrl-shift-u`/`ctrl-shift-d`, ou ⌘↑/⌘↓ : premier ou dernier fichier ; les pages non chargées sont lues d'abord ;
- `J`/`K` et ⇧-flèches : marquer en avançant ; ⇧⌘↑/⇧⌘↓ : marquer du curseur jusqu'au premier ou au dernier fichier, même non chargé. Souris : ⌘-clic marque ou démarque une ligne, ⇧-clic marque une plage. Une ligne marquée a le même rendu que dans la liste de mails : un fond de couleur (`marked`), pas un texte recoloré ;
- échap : ferme un panneau, puis démarque, puis revient à la liste de mails, telle qu'elle était.

## 7. Actions sur une ligne

Les actions portent sur les lignes marquées, sinon sur la ligne courante.

- **↩ enregistre** le fichier dans le dossier de `ui.export_directory` (~/Downloads par défaut, `configuration.md`), sans jamais écraser un fichier existant (« devis (2).pdf »), comme un clic sur une dalle. La barre de statut le confirme : « devis.pdf enregistré dans Téléchargements », ou « 4 fichiers enregistrés dans Téléchargements » pour plusieurs. Un échec (fichier introuvable, disque plein) est dit par fichier, et n'empêche pas d'enregistrer les autres.
- **⌘↩ enregistre puis ouvre** la copie avec l'app par défaut, au premier plan. Au-delà de 5 fichiers, ils sont enregistrés mais pas ouverts, et la barre de statut le dit (même règle que le menu `s`).
- **`s` ouvre le menu Enregistrer** — même touche et même icône que sur la liste de mails : le bloc `s` de la barre de statut (ou de la barre d'outils) affiche `square.and.arrow.down` aussi sur cet écran, et un clic dessus ouvre le même menu. Sur Files, ses lignes sont celles des fichiers, pas celles des mails : `f` **tous les fichiers sélectionnés** (les lignes marquées, sinon la ligne courante), enregistrés un par un dans le dossier de `ui.export_directory` comme ↩ ; `z` **sous forme de zip** : une seule archive dans ce même dossier. **La ligne `f` dit combien de fichiers elle enregistre** : son libellé porte le nombre (« Les 3 fichiers sélectionnés », avec la forme singulière à 1) ; la ligne `z` garde son libellé tel quel, sans nombre. Le zip est créé par l'app (avec `zip` du système) à partir des fichiers extraits par le noyau (`get_attachment`, comme ↩), rangés d'abord dans un dossier temporaire sous des noms distincts quand deux fichiers sélectionnés ont le même nom. L'archive s'appelle « Pièces jointes.zip » (« Attachments.zip »), sans jamais écraser une archive existante (« Pièces jointes (2).zip »), comme un fichier. La barre de statut dit le résultat : « 4 fichiers enregistrés dans Téléchargements », ou « Pièces jointes.zip enregistré dans Téléchargements (4 fichiers) » ; un fichier que le noyau ne peut pas donner est dit et n'empêche pas les autres.
- **`o` va au mail.** Cette action vise la ligne courante seulement, même s'il y a des marques. Le mail s'ouvre dans son dossier, avec les règles d'un lien `nicemailer://m/<clé>` (`ui.md`, `l`, « Lien vers ce mail » ; `locate_message`) : le message qui porte le fichier devient le message courant, déplié, et le lecteur défile jusqu'à ses dalles. Un message de l'utilisateur s'affiche dans le dossier où la conversation est rangée. **Échap revient à Files**, sur la même ligne, avec le même périmètre, les mêmes marques et le même défilement, tant qu'on est resté sur la liste de ce mail (après être allé à un autre dossier ou une autre liste, Échap est celui de la liste ; précisé le 27 novembre 2026). Un second échap revient à la liste de mails d'origine. Pendant qu'on est sur ce mail, les touches de la liste agissent normalement (`d`, `m`…). Si le mail quitte le périmètre, la ligne disparaît au retour et le curseur va à la suivante.
- **Espace : Quick Look.** Un aperçu macOS (`QLPreviewPanel`) du fichier, extrait dans le cache des pièces jointes du noyau (`get_attachment`), jamais dans Téléchargements. L'aperçu suit le curseur (`j`/`k`). Espace ou échap le ferme. Avec des lignes marquées, l'aperçu les parcourt, comme dans le Finder.

**Souris.**
- Un clic sélectionne la ligne et efface les marques. Un double-clic vaut ↩. Le clic agit tout de suite, sans attendre un éventuel double-clic, comme sur les autres écrans.
- Au bout de la ligne survolée et de la ligne courante, deux icônes : enregistrer (flèche vers le bas) et aller au mail (enveloppe). Elles se dessinent par-dessus la fin de la colonne Type, pour ne pas réserver de largeur sur chaque ligne ; le symbole de la catégorie reste au début de la colonne. Chacune agit sur sa ligne, qu'il y ait des marques ou non, et y place le curseur.
- Le clic droit ouvre un menu contextuel : Enregistrer, Enregistrer et ouvrir, Aperçu, Aller au mail. Il vise la ligne cliquée, jamais celle du curseur (le clic droit ne le déplace pas). Sur une ligne marquée, il vise les lignes marquées, sauf Aller au mail.

**Aide.** La ligne d'aide de l'écran rappelle `↩ enregistrer · ⌘↩ et ouvrir · s menu enregistrer · o aller au mail · espace aperçu · / nom · f filtrer`. La liste des touches (`?`) les ajoute dans un groupe « Files ».

## 8. Colonne de lecture (`v2`, `v3`)

En deux ou trois colonnes, le lecteur affiche **le message qui porte le fichier de la ligne courante**, déplié, et fait défiler jusqu'à ses dalles. Le message n'est pas marqué lu, contrairement à la sélection d'un mail dans la liste : on ne fait que parcourir des fichiers. La lecture attend 150 ms sans mouvement du curseur (anti-rebond), pour que `ctrl-d` ou `j` maintenu n'envoie pas un `get_thread` par ligne. Un rechargement de la liste après un événement qui laisse le curseur sur la même ligne ne relit pas le mail (précisé le 27 novembre 2026 : pendant une synchronisation, chaque rechargement relançait la lecture et le lecteur restait figé). En une colonne, rien de plus : `o` mène au mail.

**Largeur.** Le séparateur entre la liste et le lecteur se tire à la souris, comme à côté de la liste des mails. La liste de Files garde sa propre largeur, distincte de celle de la liste des mails : les deux tiers de la fenêtre, un tiers pour le mail, tant qu'on ne l'a pas tirée, puis celle laissée, retenue d'un lancement à l'autre. Elle ne descend pas sous la largeur que demandent ses colonnes (section 4) et laisse au lecteur au moins 260 points. `v` `r` lui rend les deux tiers (précisé le 27 novembre 2026 : le séparateur ne se tirait pas sur Files).

## 9. Noyau et contrat

**Nouvelle méthode `list_attachments`** (`nm_api::method::LIST_ATTACHMENTS`). Paramètres :
- le périmètre, exactement celui de `list_threads` : `folder_id` / `folder_ids` / `everything` (un seul des trois) et `filter: ThreadFilter`. Les critères qui portent sur le message sont appliqués au message (section 3). C'est le même type et le même code de filtre, pas une copie : un attribut ajouté à la liste vaut aussitôt pour Files ;
- `name: Option<String>` : le filtre `/` (partie du nom, sans casse ni accents) ;
- `kinds: Vec<AttachmentKind>`, `not_kinds: Vec<AttachmentKind>` ;
- `small_images: bool` (false par défaut : cachées) ;
- `direction: Option<AttachmentDirection>` (`received` ou `sent`) : les attributs Reçus / Envoyés ; absent, les deux sens ;
- `sort: AttachmentSort` (`date`, `name`, `sender`, `size`, `kind`) et `ascending: bool` ;
- `cursor`, `limit` (200 par défaut, 500 au plus), avec la même règle de curseur opaque que `list_threads`.

Résultat : `items: Vec<AttachmentRow>`, `next_cursor`, `hidden_small_images: Option<u32>` (compté jusqu'à 1 000, avec la première page seulement : les suivantes ont le même périmètre et les mêmes filtres, donc le même compte, et ne le recalculent pas). `AttachmentRow` contient `attachment_id`, `message_id`, `thread_id`, `folder_id`, `account_id`, `date`, `filename`, `mime_type`, `kind`, `size`, `sender_name`, `sender_address`, `sent` (le mail est de l'utilisateur, section 3), `recipient_name`, `recipient_address` (son premier destinataire, À avant Cc ; présents seulement quand `sent`), `subject`, `link_key`. Avec ces champs, la ligne s'affiche, `o` ouvre le mail et la colonne de lecture se remplit sans autre requête.

**Enregistrer et prévisualiser** réutilisent `get_attachment` et le code des dalles, sans nouvelle méthode.

**Vitesse** (`architecture.md`, « Pagination partout ») :
- objectif : première page en moins de 50 ms avec le tri par date sur une base de 100 000 pièces jointes, en moins de 300 ms avec les autres tris. Un test de performance dans `nm-store` le vérifie sur une base générée ;
- le tri par date parcourt les messages dans l'ordre d'un index de date et s'arrête après `limit` lignes. Les autres tris peuvent demander un index sur `attachment` (`size`, nom normalisé) : à ajouter par migration (`docs/migrations.md`) si l'objectif n'est pas atteint ;
- les doublons (section 3) ne sont pas recalculés par une fenêtre SQL sur tout le périmètre à chaque page. Ils ne sont pas non plus stockés : un drapeau calculé à l'ingestion du corps (essayé d'abord) est faux quand les corps arrivent du plus récent au plus ancien (première synchronisation), cache le fichier quand l'occurrence la plus ancienne n'est pas listée, et reste faux après la suppression de cette occurrence ou la fusion de deux conversations. Pour chaque ligne candidate, la requête vérifie d'abord, par l'index `idx_attachment_file` (taille, type, nom), qu'une autre copie du fichier existe ; c'est rarement le cas, et la vérification s'arrête là. Sinon, elle parcourt les messages liés à celui de la ligne (lui-même, sa conversation, ses copies par `link_key`) et leurs pièces jointes, à la recherche d'une occurrence plus ancienne et listée. Elle ne part jamais de toutes les copies du fichier : une partie texte sans nom de 119 octets revient 8 000 fois dans une vraie boîte, et les relire pour chaque copie prenait une minute (précisé le 27 novembre 2026) ;
- le périmètre est un test sur le message (`folder_id`, `account_id`), jamais sur le rôle du dossier : SQLite l'applique alors avant la vérification des doublons et le test des images du corps HTML, et non après, sur toutes les pièces jointes de la boîte (Work trié par nom prenait 50 s sur 160 000 pièces jointes). Les dossiers de Work sont lus avant la requête ; Toutes les archives s'écrit « hors Corbeille, Indésirables et Bannis », pour que le tri par date parcoure les dates. Avec le tri par date, un périmètre de dossiers qui contient au moins 5 % des messages parcourt les dates ; un plus petit lit ses dossiers puis trie (compteurs `folder.total_count`) ;
- le sens d'un mail (`sent`) suit la règle de la liste de mails, déjà décidée par le noyau pour la colonne de l'expéditeur (« le nôtre ») : le filtre Reçus / Envoyés est un test sur le message, appliqué dans la requête paginée comme le périmètre, pour qu'une page de 200 lignes ne soit pas vide alors que la suivante a des envois. Le tri par De / À porte sur le nom affiché : celui de l'expéditeur, ou du premier destinataire pour un envoi ;
- la catégorie (`kind`) est stockée dans `attachment` à l'ingestion (migration, avec un rattrapage des lignes existantes), pour que le filtre Type… utilise une colonne et non une fonction sur `mime_type` et le nom.

**Événements.** L'écran recharge sa page dans les mêmes cas que la liste de mails (`evenements.md`) : arrivée d'un message ou de son corps, déplacement, suppression, changement de tag. Le curseur reste sur la même pièce jointe (`attachment_id`). Si elle n'est plus dans le périmètre, il va à la suivante.

**Droits.** L'agent MCP n'y a pas accès (méthode hors de la liste permise). Pas d'outil MCP ni de commande CLI dédiée dans cette version (`nicemailer call list_attachments` suffit). Dans `docs/contract.md`, la colonne CLI est « — ».

## 10. Localisation

Toutes les chaînes passent par le String Catalog, en anglais et en français : le nom de l'écran, les titres des colonnes, les catégories, « sans nom », les messages de la barre de statut et de l'aide, les pastilles et les lignes du menu contextuel.

## 11. Documentation

Dans la même modification :
- `docs/files-screen.md` : la nouvelle page (périmètre, exclusions, touches) ;
- `docs/keymap.md` : `;F`, et les touches de l'écran ;
- `docs/contract.md` : la ligne `list_attachments`, et `kind` dans `AttachmentView` ;
- `CHANGELOG.md`, sous `## Unreleased` : « New Files screen (`;F`): every attachment of the current list, to save, preview or open its mail. »
- `ui.md` : la ligne `F Files` du menu `;` (fait avec cette spec).

## 12. Tests

**Noyau (Rust)** :
- périmètre : dossier, Work, All Mail, Everything, vue « all », liste d'un tag, d'un groupe, d'un contact ;
- un critère qui porte sur le message : dans une conversation d'Alice et Bob, « De : alice » ne donne que les fichiers d'Alice ;
- exclusions : image `cid:` affichée exclue, image intégrée non affichée gardée, doublon dans une réponse gardé une seule fois sur la plus ancienne occurrence quel que soit l'ordre d'arrivée des corps, même message dans deux dossiers ou deux comptes, occurrence plus ancienne hors du périmètre ou supprimée, conversations fusionnées, petites images cachées puis réaffichées, et le compte `hidden_small_images` ;
- filtres `name` (casse, accents), `kinds` et `not_kinds` ;
- fichiers envoyés : un envoi à Helen rangé dans Sent, et un autre classé avec sa conversation dans Archive, sont listés avec `sent` et leur premier destinataire ; « avec : helen » liste les reçus et les envoyés, « de : helen » les reçus seulement ; `direction` garde un seul sens, sur plusieurs pages ; le tri par De / À range un envoi à Helen avec les fichiers reçus d'elle ;
- chaque tri dans les deux sens, stabilité entre pages, curseur refusé avec un autre tri ;
- catégories : les cas de `AttachmentDisplayTests` passés en Rust ;
- performance (section 9).

**App (Swift Testing, `InterfaceController` contre `FakeCore`)** :
- `;F` depuis Archive avec recherche et attributs : les paramètres envoyés reprennent le périmètre, sans les marques ;
- retirer une pastille élargit Files sans toucher la liste de mails, et le périmètre est recalculé à l'entrée suivante ;
- `ctrl-d`/`ctrl-u`, `J`/`K`, ↩ (une ligne et plusieurs), ↩ encore sur un fichier déjà enregistré (« devis (2).pdf », jamais d'écrasement ni d'erreur), ⌘↩ au-delà de 5, `o` puis échap qui revient à Files sur la même ligne, puis échap qui revient à la liste ;
- le menu `s` sur Files : ses deux lignes (`f` tous les fichiers sélectionnés, `z` en zip), absentes de la liste de mails et réciproquement, le nombre de fichiers enregistrés porté par le libellé de `f` (et l'absence de nombre sur `z`), l'archive créée et numérotée à la seconde demande, deux fichiers de même nom rangés sous des noms distincts dans le zip ;
- tri par en-tête et par `v` ;
- colonne de lecture : anti-rebond, message non marqué lu ;
- Reçus / Envoyés : les paramètres envoyés (`direction`), les pastilles, l'un remplace l'autre ; la colonne De / À d'un envoi (« → » et le destinataire) ;
- un événement qui retire la ligne courante.

**Scénarios d'interface** (`apps/NiceMailer/UITests/files-*.uiscript`). Chaque nouvelle vue cliquable reçoit un `.uiTarget(...)`, et l'état de l'écran (ligne courante, périmètre, tri) est exposé dans `Runner.state()` :
- ouvrir Files depuis Archive filtrée, naviguer, enregistrer, enregistrer encore le même fichier (« (2) »), aller au mail et revenir ;
- `s` puis `f` (tous les fichiers marqués) et `s` puis `z` (le zip, puis « (2).zip »), lignes marquées en fond comme dans la liste de mails ;
- clic sur un en-tête, double-clic, icônes au survol, menu contextuel ;
- `v3` avec la colonne de lecture ;
- « avec : … » depuis la liste de mails, puis `;F` : reçus et envoyés, la flèche sur les envois ; `f` Envoyés puis Reçus ;
- captures dans les trois thèmes, en clair et en sombre, dans une fenêtre large et dans une fenêtre étroite (ordre de rétrécissement des colonnes).

## 13. Choix faits par défaut, à valider

Ces points n'ont pas été tranchés explicitement. La spec retient l'option indiquée :
- retirer la pastille du dossier mène à All Mail de la vue, pas à Everything ;
- un doublon est gardé sur sa plus ancienne occurrence listée ;
- le seuil des petites images est 20 Ko, en dur (pas de réglage dans `config.toml`) ;
- la catégorie passe de l'app au noyau ;
- le tri n'est pas gardé après un relancement ;
- un brouillon (Drafts) compte comme un mail de l'utilisateur, donc comme un envoi : c'est la règle de la liste de mails. Ses fichiers ne sont pas encore partis ; les exclure de « envoyés » demanderait un troisième sens ;
- un envoi nomme son premier destinataire seul, comme la liste, sans « +2 » pour les autres.
