# NiceMailer : signatures HTML

Statut : proposé (11 décembre 2026) ; questions ouvertes tranchées le même jour (repliage, insertion, logo sombre, `Content-ID`). Étend la signature en texte brut (`configuration.md`, section 6, « Signatures » ; `reponse.md`, section 4, « Signature ») à une signature HTML complète : mise en page en tableau, logo et icônes, styles. Complète `edition.md` (sections 3, 5, 8, 10 et 11, et la question ouverte « Signature » de la section 14), `ia.md` (section 5, segments), `brouillons.md` (section 7, fichiers déposés par l'app) et `ui.md` (« Affichage d'une conversation », repliage). Réalisée, elle remplace la règle de `reponse.md` (section 4) qui interdit l'insertion d'une signature dans un brouillon mis en forme (section 8).

## 1. Objet

Beaucoup d'utilisateurs ont une signature produite ailleurs : par un générateur en ligne, par le service communication de leur entreprise, ou copiée depuis leur ancien client mail. Elle contient en général un tableau de mise en page, un logo, des icônes de réseaux sociaux, des couleurs et des polices précises. Le schéma de l'éditeur (`edition.md`, section 5) n'accepte rien de tout cela, et ne doit pas l'accepter : il sert à écrire un mail, pas à reproduire une maquette.

Ce document spécifie comment une telle signature est importée, stockée, nettoyée, affichée dans un brouillon et envoyée, sans élargir le schéma de l'éditeur ni faire confiance à ce qu'il produit.

## 2. Principes

- **La signature HTML n'est pas du texte du mail.** Dans un brouillon mis en forme, elle forme un bloc unique et non modifiable (un nœud atomique de l'éditeur). Il est là en entier ou il n'est pas là : il n'y a pas d'état « signature à moitié modifiée ».
- **Le noyau insère le HTML de la signature à l'envoi.** L'éditeur n'en garde qu'un marqueur vide. Le HTML qui part vient de la configuration, déjà nettoyé, jamais de l'éditeur. C'est la règle « le noyau décide de ce qui part » (`edition.md`, section 2) appliquée à la signature : un éditeur bogué ou un collage ne peut pas faire partir de HTML de signature.
- **Une seconde liste fermée, propre aux signatures.** Elle est plus large que celle du texte du mail (tableaux, images, styles de mise en page), mais elle reste fermée. Elle est appliquée une fois, à la lecture de la configuration, et non à chaque envoi.
- **Les images voyagent avec le mail.** Elles sont jointes en `multipart/related` et appelées par `cid:`. Pas d'image distante (pistage, blocage par Outlook et HEY, requête réseau à chaque lecture), pas d'URI `data:` (retirées par Gmail et Outlook).
- **La version texte reste la référence du texte seul.** Toute adresse qui a une signature HTML a aussi une signature texte, utilisée en mode texte seul et dans la partie `text/plain`. Le mode de rédaction reste le choix de l'utilisateur : une signature HTML ne force pas le mode mis en forme.
- **Fichiers texte, propres à chaque Mac.** Comme la signature texte, la signature HTML vit à côté d'`accounts.toml`, lisible et versionnable, et n'est pas synchronisée entre les Mac (`synchronisation-configuration.md`, section 4 : chacun garde sa signature sur une boîte partagée).

## 3. Périmètre

| Dans cette version | Plus tard |
| --- | --- |
| Import depuis le presse-papiers et depuis un fichier `.html`, aperçu clair et sombre, version texte proposée | Éditeur visuel de signature |
| Tableaux, images locales, styles de la liste fermée (section 5) | Variables (`{nom}`, `{téléphone}`) |
| Images distantes et `data:` converties en fichiers à l'import (app) | Conversion à l'import dans le CLI (il refuse et liste les images distantes) |
| Nœud atomique dans le mode mis en forme ; signature texte en texte seul | « Rendre modifiable » : transformer le nœud en paragraphes de l'éditeur |
| Changement d'expéditeur entre signatures texte, HTML ou absentes, insertion comprise dans un brouillon mis en forme (section 8) | |
| `multipart/related`, copie dans Drafts, réouverture d'un brouillon venu d'un autre Mac | |
| Repliage de nos signatures HTML dans le lecteur, et des marqueurs de signature d'autres clients (section 11) | |
| Avertissement d'un logo invisible sur fond sombre ou clair (section 6) | |
| CLI : `nicemailer account signature` | Méthode pour l'agent MCP (il n'a pas le droit de modifier les comptes) |

## 4. Stockage

### Fichiers

```
~/.config/nicemailer/
  accounts.toml
  signatures/
    pro.html
    pro/
      logo.png
      linkedin.png
```

- Une signature HTML a un **nom** : 1 à 64 caractères parmi `a-z`, `0-9` et `-`. Le nom désigne le fichier `signatures/<nom>.html` et le dossier d'images `signatures/<nom>/`. Comme le nom n'est jamais un chemin, il ne permet pas de sortir du dossier (`..`, `/`, liens symboliques refusés).
- Le HTML appelle ses images par leur seul nom de fichier (`<img src="logo.png">`), un nom simple sans chemin et pris dans son dossier.
- Plusieurs adresses peuvent partager la même signature (le même nom).
- À l'import, le nom est tiré de l'adresse (`alice@example.org` donne `alice-example-org`). En cas de collision, on ajoute un suffixe `-2`, `-3`, etc.

### `accounts.toml`

```toml
[accounts.pro]
email = "alice@example.org"
signature = """
Alice Martin
Studio Exemple · +33 1 23 45 67 89
"""
signature_html = "alice-example-org"

[[accounts.pro.identities]]
email = "contact@example.org"
signature_html = "alice-example-org"
```

- `signature_html` est le nom d'une signature HTML. On le trouve sur le compte (adresse principale) et sur chaque identité, comme `signature`.
- `signature` (texte) garde ses règles (`configuration.md`, section 6). Si une adresse a `signature_html` sans `signature`, sa version texte est **dérivée** du HTML à la lecture (section 7).

### Lecture et validation

- **Validation séparée** : un fichier de signature invalide ne fait pas refuser `accounts.toml`. On suit le précédent de `keymap.toml` (`configuration.md`, section 1) : refuser tous les comptes pour un logo trop lourd serait disproportionné. L'adresse se replie alors sur sa signature texte, et un avertissement de configuration nomme le fichier et la raison (`signature_html_missing`, `signature_html_too_large`, `signature_image_*`, section 14).
- **Nettoyage à la lecture** (section 5). Ce qui est retiré d'un fichier écrit à la main fait l'objet d'un avertissement, sans refus : le fichier lui-même n'est jamais réécrit par le noyau (`configuration.md`, section 7).
- **Surveillance** : le dossier `signatures/` est surveillé comme `accounts.toml`. Une modification recharge la signature. Les brouillons ouverts gardent leur aperçu jusqu'à leur réouverture, et l'envoi prend toujours la version courante (section 9).
- **Limites** : HTML de 64 Kio au plus après nettoyage ; 8 images au plus ; 128 Kio par image et 256 Kio pour l'ensemble des images d'une signature. Une signature est un objet répété dans chaque mail : chaque Kio est payé à chaque envoi.
- **Dimensions** : 2 000 × 2 000 pixels au plus par image, lues dans l'en-tête avant tout décodage. Un PNG de 128 Kio peut se décompresser en centaines de Mo (bombe de décompression) ; le noyau, qui décode les images transparentes (section 6), ne s'y expose pas.
- **Formats d'image** : PNG, JPEG, GIF, reconnus par leurs premiers octets et non par l'extension. Le SVG est exclu (il peut contenir du script, et Outlook et Gmail ne l'affichent pas). Le WebP aussi (Outlook ne l'affiche pas).

### Durée de vie des fichiers

- Le noyau crée les fichiers à l'enregistrement d'un import (section 13, `update_account`).
- Il supprime une signature (fichier et dossier) quand plus aucune adresse ne la désigne **et** qu'il l'a créée lui-même. Il le sait grâce au commentaire `<!-- nicemailer: imported -->` en tête du fichier. Une signature écrite à la main, sans ce commentaire, n'est jamais supprimée.

## 5. Liste fermée des signatures

Elle est appliquée par ammonia, avec un filtre de styles propre au noyau (`nm-store`, `signature_html.rs`). Les valeurs sont définies une fois, dans le noyau.

### Balises

| Gardées | Retirées avec leur contenu | Retirées, contenu gardé |
| --- | --- | --- |
| `p`, `br`, `div`, `span`, `strong`, `b`, `em`, `i`, `u`, `a`, `font`, `h1`, `h2`, `h3`, `ul`, `ol`, `li`, `hr`, `table`, `thead`, `tbody`, `tr`, `td`, `th`, `img` | `script`, `style`, `head`, `title`, `meta`, `link`, `object`, `iframe`, `svg`, `form`, `noscript`, commentaires (y compris les commentaires conditionnels d'Outlook `<!--[if mso]>`) | toute autre balise (`center`, `section`, `o:p`…) |

`b`, `i` et `font` sont gardées parce que les générateurs et les anciens clients les produisent, et qu'aucun client mail ne les rend mal. `<style>` est retirée : on ne garde que les styles écrits dans les balises, les seuls que Gmail et Outlook respectent toujours.

### Attributs

| Balise | Attributs |
| --- | --- |
| toutes | `style` (filtré, ci-dessous) |
| `a` | `href` (`http`, `https`, `mailto`, `tel`), `title` ; `rel="noopener noreferrer"` ajouté |
| `img` | `src` (nom de fichier du dossier de la signature, section 6), `alt`, `width`, `height` (nombres entiers) |
| `table`, `td`, `th`, `tr` | `width`, `height`, `align`, `valign`, `colspan`, `rowspan`, `cellpadding`, `cellspacing`, `border`, `bgcolor` |
| `p`, `div` | `align` |
| `font` | `color`, `face` (nom de police sûr, `edition.md`, section 5), `size` (1 à 7) |

Tous les autres attributs sont retirés, notamment `class`, `id`, `data-*`, `on*` et `background`.

### Styles

**Propriétés gardées** : `color`, `background-color`, `font-family`, `font-size`, `font-weight`, `font-style`, `text-decoration`, `text-align`, `text-transform`, `vertical-align`, `line-height`, `letter-spacing`, `white-space`, `margin` et `padding` (et leurs côtés), `border` (et ses côtés, `-width`, `-style`, `-color`, `-radius`), `border-collapse`, `border-spacing`, `width`, `height`, `min-width`, `max-width`, `display` (`block`, `inline`, `inline-block`, `table`, `table-cell`, `table-row`), `float` (`left`, `right`, `none`).

**Valeurs** :
- couleurs `#rgb`, `#rrggbb`, `rgb()`, `rgba()`, ou nom CSS ;
- longueurs : nombre suivi de `px`, `pt`, `em` ou `%`, ou `0`, ou `auto` ;
- polices : noms sûrs (`edition.md`, section 5) et familles génériques ;
- mots-clés de la propriété.

Une valeur qui contient `url(`, `expression`, `var(`, `\`, `/*` ou `@` retire la propriété entière. `!important` est retiré et la valeur gardée.

**Retirées** : toute autre propriété, en particulier `position`, `background-image`, `content`, `behavior`, `-moz-binding`, `display: none` et `visibility` (un texte caché dans une signature ne sert qu'à tromper).

### Rapport de nettoyage

Le nettoyage renvoie la liste de ce qu'il a retiré, regroupé par sorte (balise, attribut, propriété, image) avec le nombre de chaque, par exemple « 3 images distantes », « `position` (2) ». Les réglages l'affichent sous l'aperçu (section 12) et un avertissement de configuration le reprend pour un fichier écrit à la main.

## 6. Images

- **Dans le fichier** : `src` donne un nom de fichier du dossier `signatures/<nom>/`. Tout autre `src` retire l'image : `http(s):`, `data:`, `cid:`, ou un chemin.
- **Taille d'affichage** : une `img` sans `width` ni `height` reçoit, au nettoyage, les dimensions en pixels de son fichier. Sans elles, Outlook affiche un logo « @2x » à deux fois sa taille. Si l'image est plus large que 600 px, ses dimensions sont réduites à 600 px de large, proportionnellement, avec un avertissement.
- **À l'import (app)** :
  - les URI `data:` du HTML sont décodées et écrites comme fichiers ;
  - les images distantes sont listées dans l'aperçu avec un bouton « Télécharger les images ». L'app les télécharge (session éphémère, sans cookies, 10 s par image, limites de la section 4) et les dépose dans `incoming.noindex` comme une pièce jointe (`brouillons.md`, section 7) ;
  - une image non téléchargée est retirée.

  C'est l'app qui télécharge, parce que le noyau n'a pas de client HTTP générique et ne doit pas en avoir pour cela.
- **Collage d'une archive web** : Safari et Mail copient une `com.apple.webarchive`, qui contient les images. L'app en lit les sous-ressources et les dépose comme ci-dessus, sans téléchargement (à vérifier au prototype, section 16).
- **À l'envoi** : chaque image devient une partie `image/*` d'un `multipart/related` (section 9), avec `Content-ID: <sig.<sha256 des octets, 16 caractères hexadécimaux>.<aléa>@nicemailer.invalid>`, `Content-Disposition: inline; filename="logo.png"` et un encodage `base64`. Le `src` devient `cid:…`.
- **`Content-ID` unique à chaque mail** (décision du 11 décembre 2026). La RFC 2045 (section 7) veut un `Content-ID` unique au monde, et la RFC 2392 en fait l'adresse d'une partie (`cid:`). Un identifiant qui ne dépendrait que des octets permettrait aux clients de garder l'image en cache d'un mail à l'autre, mais il serait le même dans tous nos mails : on respecte la norme. L'empreinte reste dans l'identifiant pour la lecture d'un MIME à la main ; l'aléa (64 bits) le rend unique. Les deux versions du MIME d'un même mail (avec et sans `Bcc`) partagent les mêmes identifiants (section 9).

### Logo invisible sur fond sombre ou clair

Un logo sombre sur fond transparent disparaît chez un destinataire qui lit en thème sombre ; un logo blanc sur fond transparent disparaît sur fond blanc. L'aperçu le montre (section 12), mais le noyau le **signale aussi de lui-même** (décision du 11 décembre 2026) : l'utilisateur qui ne regarde que l'aperçu clair ne le verrait pas.

- **Images concernées** : PNG et GIF avec transparence (canal alpha, `tRNS`, couleur transparente d'un GIF ; première image d'un GIF animé). Un JPEG n'a pas de transparence : son fond, opaque, voyage avec lui.
- **Image transparente** : au moins 10 % de pixels d'opacité inférieure à 50 % (alpha < 128). En dessous, le fond est l'image elle-même.
- **Mesure** : la **luminance relative moyenne** des pixels opaques (alpha ≥ 128), chaque pixel converti de sRGB en lumière linéaire (WCAG 2.2, « relative luminance »), et sa luminance pondérée par son opacité. Les pixels transparents ne comptent pas.
- **Seuils** : contraste (WCAG) inférieur à **3:1**, celui qu'exigent les éléments graphiques (WCAG 2.2, critère 1.4.11) :
  - contre un fond sombre `#121212` (le fond du thème sombre de Gmail et du Material Design ; luminance 0,0060) : luminance moyenne **< 0,118** → « Logo peu visible sur fond sombre » ;
  - contre un fond blanc : luminance moyenne **> 0,30** → « Logo peu visible sur fond blanc ».
- **Effet** : un avertissement (`signature_image_dark`, `signature_image_light`) avec le nom de l'image, dans le rapport de l'import (section 13) et sous l'aperçu des réglages, avec un conseil : « Ajoutez un fond opaque à l'image, ou un contour clair. » Rien n'est refusé ni modifié : l'image peut être voulue ainsi, et la corriger n'est pas le rôle du noyau. Un fichier écrit à la main reçoit le même avertissement de configuration.
- **Limite connue** : la moyenne peut masquer un logo bicolore (un texte noir à côté d'un symbole jaune passe le seuil alors que le texte disparaît). La part de pixels sous le seuil serait plus fine ; la moyenne, plus simple à expliquer, est retenue, et les tests gardent un tel logo comme cas connu.
- **Décodage** : par le noyau, avec des décodeurs PNG et GIF en Rust pur (`png`, `gif`), dans les limites de la section 4.

## 7. Version texte

- Chaque adresse avec une signature HTML a une version texte. Elle sert au mode texte seul, à la partie `text/plain` et au passage au texte seul (`edition.md`, section 3).
- **Dérivée** (`signature_html::to_text`), quand `signature` est absente, et proposée à l'import :
  - chaque bloc (`p`, `div`, `h1`-`h3`, `li`, `tr`) donne une ligne ;
  - les cellules d'une même ligne de tableau sont jointes par ` · `, sans cellule vide ;
  - les images donnent leur `alt` s'il n'est pas vide, sinon rien ;
  - un lien dont le texte diffère de l'adresse est écrit « texte <adresse> » (comme `mail_html::to_text`) ; un lien `tel:` ou `mailto:` dont le texte est le numéro ou l'adresse donne ce texte seul ;
  - les espaces sont réduits et les lignes vides consécutives fusionnées ;
  - le résultat est nettoyé comme une signature texte (`configuration.md`, section 6) et tronqué à 2 000 caractères.

  Cette conversion est distincte de `mail_html::to_text`, qui ne lit que la liste fermée du texte du mail et ne sait pas lire les tableaux.
- **Écrite** : l'utilisateur peut corriger la version proposée. Elle est alors enregistrée dans `signature` et n'est plus recalculée. Le bouton « Recalculer depuis le HTML » des réglages la remplace.

## 8. Dans le brouillon

### Le nœud `signature`

- Le nœud Tiptap `signature` (`apps/editor`) est atomique (`atom: true`), non éditable, et de niveau bloc. Il n'existe que dans le mode mis en forme.
- **Affichage** : le HTML d'aperçu (section 13, `get_signature`) dans une racine *shadow DOM*. Le CSS de l'éditeur (marges des paragraphes, police, couleurs du thème) ne s'applique pas à la signature, et celui de la signature ne fuit pas dans l'éditeur. La signature est montrée **telle que le destinataire la verra**, sans les couleurs du thème sombre de l'app, sur un fond blanc légèrement détaché (bordure fine), pour ne pas faire croire qu'elle s'adaptera au thème du destinataire.
- **Images** : l'aperçu les reçoit en URI `data:`. La politique de contenu de l'éditeur gagne `img-src data:` ; le réseau reste bloqué (règle de contenu WebKit, `edition.md`, section 4).
- **Interaction** : un clic ou une flèche sélectionne le nœud entier, `⌫` ou `⌦` le supprime, `⌘Z` le rétablit. Le curseur passe par-dessus. Un collage ne peut pas créer de nœud : le `parseHTML` du nœud ne reconnaît que le marqueur, et le marqueur n'est accepté que dans un `load` de l'hôte.
- **Sérialisation** : `<div data-nm-signature=""></div>`. Le marqueur ne nomme ni l'adresse ni la signature. Il veut dire « la signature HTML de l'expéditeur du brouillon, au moment de l'envoi ». Il ne peut donc pas désigner une signature d'une autre adresse.
- **Au plus un nœud** : un second marqueur au chargement est retiré.

### Création

Le noyau crée toujours le corps en texte, avec la signature texte (`reponse.md`, section 4, sans changement). En mode mis en forme, l'éditeur convertit ce texte (`textToRichDoc`, `fromText`, `edition.md`, section 3) ; l'hôte lui passe dans `load` la signature de l'expéditeur (`signature: {text, html}`). Si `html` est présent, le bloc `-- ` suivi de la signature texte, trouvé selon la règle de `nm_core::signature::find` (premier bloc exact, hors de la citation), devient le nœud. Sinon, la conversion ne change pas.

### Changement de mode

- **Texte seul → mis en forme** : comme à la création.
- **Mis en forme → texte seul** : la conversion du noyau (`html_to_text`) remplace le marqueur par `-- ` suivi de la signature texte de l'expéditeur, passée par l'hôte (paramètre `signature` de `html_to_text`, section 13). La conversion reste faite à un seul endroit (`edition.md`, section 3), et l'avertissement « La mise en forme sera perdue » ne compte pas le nœud comme une mise en forme : en texte seul, la signature texte le remplace sans perte voulue.

### Changement d'expéditeur

La règle actuelle est gardée : seule une signature laissée telle quelle est remplacée. Pour le nœud, elle est toujours vraie : il est présent, donc intact, ou il a été supprimé.

| Mode mis en forme : avant → après | Effet |
| --- | --- |
| HTML → HTML | Le nœud reste ; l'hôte envoie `setSignature` avec le nouvel aperçu |
| HTML → texte seul | Le nœud est remplacé par des paragraphes : `-- ` puis la nouvelle signature texte |
| HTML → aucune | Le nœud est retiré |
| texte → HTML | Le bloc de l'ancienne signature texte, trouvé dans `ai_view` comme aujourd'hui, est remplacé par le nœud |
| aucune → HTML | Le nœud est inséré (ci-dessous) |
| aucune → texte seul | Des paragraphes `-- ` et la signature texte sont insérés (ci-dessous) |
| nœud supprimé par l'utilisateur | Rien |

`update_draft` rend le changement comme aujourd'hui (`TextChangeView`), avec un champ `node: true` quand le texte de remplacement est le nœud. L'éditeur l'applique en une étape d'annulation. En texte seul, rien ne change : le changement porte sur les signatures texte.

**Insertion dans un brouillon mis en forme** (décision du 11 décembre 2026, la règle « jamais insérée » de `reponse.md`, section 4, est levée, pour les signatures texte comme HTML). Elle avait été écartée parce que le texte de l'éditeur n'a pas de `>` pour trouver la citation. Le noyau, lui, en a : `mail_html::ai_view` écrit chaque bloc de premier niveau comme dans la partie texte du mail, un `blockquote` en lignes `> `, et sait quel bloc donne quelles lignes. La place se trouve donc par la règle du texte seul (`nm_core::segments::quoted_part_start` : ligne d'introduction, ligne citée ou bloc d'un transfert), appliquée au texte d'`ai_view`, puis ramenée au **bloc** qui la contient :

- la signature est insérée **avant ce bloc** ; sans citation ni transfert, après le dernier bloc ;
- pas d'insertion si le texte a déjà une signature (`segments::has_signature`), comme en texte seul ;
- le changement est rendu par un index de bloc (`TextChangeView.before_block`), pas par une position dans le texte : les préfixes qu'`ai_view` ajoute (`> `, puces, numéros) n'existent pas dans le texte de l'éditeur, et une position de caractère tomberait à côté ; un index de bloc de premier niveau est le même des deux côtés ;
- l'éditeur insère le nœud, ou les paragraphes de la signature texte précédés d'un paragraphe vide, avant le bloc d'index donné, en une étape d'annulation. Si le document n'a plus ce nombre de blocs (l'utilisateur a tapé entre-temps), il n'insère rien : l'app n'applique déjà le changement que si l'éditeur tient le texte enregistré (`reponse.md`, section 4).

Coût : faible. La reconnaissance de la citation existe (`segments`), et les blocs d'`ai_view` aussi ; il reste l'index de bloc, sa prise en compte par l'éditeur, et les tests.

### IA

`mail_html::ai_view` montre le nœud sous la forme `-- `, suivi de la signature texte, dans un bloc qui n'appartient pas à l'utilisateur. Les règles des segments (`ia.md`, section 5) le reconnaissent donc comme une signature, que l'IA ne récrit jamais. `draft.own_text` ne le contient pas. Le modèle est prié de ne pas signer, comme pour une signature `-- ` (`ia.md`, « Rédiger à partir des notes »).

### Brouillon laissé vide

Un nouveau mail qui ne contient que le nœud est « laissé vide » (`reponse.md`, section 3). `is_blank` voit le texte converti, où le nœud est `-- ` suivi de la signature.

## 9. Envoi

### Ordre des opérations (`mail_html`)

1. Le HTML du brouillon passe par la liste fermée du texte du mail (`edition.md`, section 10). Celle-ci accepte seulement le marqueur, un `div` vide avec `data-nm-signature`, et retire tout contenu qu'on y aurait glissé.
2. Les styles sont écrits dans les balises du texte de l'utilisateur.
3. Le premier marqueur est remplacé par `<div class="nm-signature">`, suivi du HTML nettoyé de la signature de l'expéditeur (adresse `From` du brouillon, au moment de l'envoi), où chaque `src` devient `cid:`. Les autres marqueurs sont retirés.
4. Le résultat est placé dans le document minimal.

Si l'expéditeur n'a plus de signature HTML (configuration changée depuis), le marqueur est remplacé par sa signature texte en paragraphes, précédée de `-- `. Sans aucune signature, le marqueur est retiré. Il n'y a pas d'échec d'envoi pour une signature.

Aucune ligne `-- ` n'est ajoutée dans la partie HTML : la plupart des clients ne l'affichent pas, et elle surprend sous une signature mise en page. La partie `text/plain` la garde (RFC 3676).

### Texte brut

`mail_html::to_text` remplace le marqueur par `-- ` suivi de la signature texte de l'expéditeur.

### Mise en forme réelle

Un marqueur remplacé par une signature HTML compte comme mise en forme réelle (`edition.md`, section 10, « MIME ») : le mail part en `multipart/alternative`, même si le texte de l'utilisateur n'a aucune mise en forme. Sinon, la signature HTML disparaîtrait sans le dire.

### MIME

| Signature HTML | Images | Corps du mail |
| --- | --- | --- |
| Non | | Inchangé (`edition.md`, section 10) |
| Oui | Non | `multipart/alternative` : `text/plain`, `text/html` |
| Oui | Oui | `multipart/alternative` : `text/plain`, puis `multipart/related` (`type="text/html"`) : `text/html`, puis les images |

Avec des pièces jointes, l'ensemble est la première partie d'un `multipart/mixed` (`compose::build_message`). Les images comptent dans la taille du mail (avertissement à 25 Mo, extension `SIZE`). Les deux versions du MIME (avec et sans `Bcc`, `reponse.md`, section 7) ont les mêmes parties et les mêmes `Content-ID`.

### Mode texte seul

En mode texte seul, c'est la signature texte qui part, sans image. C'est voulu : le texte seul est un choix de l'utilisateur, ou d'une liste de diffusion qui l'exige.

### Copie dans Drafts

`append_draft` construit la copie comme le mail final (`edition.md`, section 11) : avec la signature développée et ses images.

## 10. Brouillon rouvert depuis le serveur

Un brouillon lu dans Drafts (écrit sur un autre Mac) dont la partie HTML contient un `div.nm-signature` : à la lecture, le noyau remplace ce bloc par le marqueur avant de stocker `draft.body`. Le brouillon se rouvre donc avec le nœud, qui montre **la signature de ce Mac** pour cet expéditeur. C'est cohérent avec la règle des signatures propres à chaque Mac : sur une boîte partagée, le brouillon commencé par un collègue et repris par un autre part avec la signature du second.

Sans ce bloc (brouillon d'un autre client), rien ne change : l'éditeur réduit le HTML à son schéma (`edition.md`, section 11).

## 11. Repliage dans le lecteur

Décision du 11 décembre 2026 : **maximiser le repliage automatique des signatures**. Une signature repliée est remplacée par la ligne « ··· » cliquable, et `T` montre tout (`ui.md`, « Affichage d'une conversation ») ; rien n'est perdu.

- **Nos signatures** : un mail envoyé par NiceMailer porte sa signature HTML dans `div.nm-signature` (section 9). Le lecteur la replie, comme `gmail_signature` et `moz-signature` : le nettoyage du HTML reçu garde déjà les classes (`ingest.rs`, `sanitize_html`), et `.nm-signature` rejoint les règles qui cachent les signatures (`MailFrame.quoteHiding`). La partie texte, elle, a `-- ` (section 9), déjà replié. Cela vaut pour nos mails dans Envoyés comme pour les mails reçus d'un autre utilisateur de NiceMailer.
- **Marqueurs d'autres clients**, à ajouter s'ils se vérifient sur des mails réels (anonymisés dans les tests) : `id="Signature"` d'Outlook sur le web (`#nm-Signature` après le préfixe des identifiants), `id="ms-outlook-mobile-signature"` d'Outlook pour iOS et Android, `protonmail_signature_block` de Proton Mail, `id="AppleMailSignature"` de Mail sur iOS. Ce dernier est connu pour contenir parfois le texte tapé par l'utilisateur, quand le curseur était dans la signature : il n'est replié que si son texte est celui que la vue texte classe en signature ou en mention, comme `gmail_quote` n'est caché qu'avec sa ligne d'attribution.
- **Sans marqueur** : le bloc d'identité en fin de texte (`ui.md`, « Affichage d'une conversation », « Bloc d'identité »), mesuré sur une vraie boîte en décembre 2026.
- **Un expéditeur peut mettre `nm-signature` sur son propre texte** pour le faire replier : il ne cache rien qu'un clic ou `T` ne montre, comme `gmail_signature` aujourd'hui.

## 12. Réglages

Dans Réglages > Comptes > « Adresses et signatures » (`docs/accounts.md`), pour chaque adresse :

- **Signature** : un choix « Texte » ou « HTML ».
  - **Texte** : le champ actuel, sans changement.
  - **HTML** :
    - les boutons « Coller » (lit `public.html` ou une archive web du presse-papiers ; à défaut de HTML, le dit), « Choisir un fichier… » (panneau d'ouverture, `.html` ou `.htm`) et « Retirer » ;
    - un **aperçu** dans une `WKWebView` sans réseau ni script, côte à côte sur fond clair et sur fond sombre (blanc et gris très foncé). Un logo noir sur fond transparent disparaît chez un destinataire en thème sombre, et c'est le seul endroit où l'utilisateur peut le voir avant ses correspondants ;
    - le **rapport de nettoyage** (section 5), les avertissements de logo peu visible (section 6) et la liste des images distantes avec « Télécharger les images » (section 6) ;
    - la **version texte**, champ modifiable prérempli (section 7), avec « Recalculer depuis le HTML ».
- **Enregistrer** envoie toute la liste par `update_account`, comme aujourd'hui. Un import non enregistré est abandonné (ses fichiers sont nettoyés par le ramasse-miettes d'`incoming.noindex`).
- Si `compose.format` est `text` au moment d'enregistrer une signature HTML, une note le dit sous l'aperçu : « Vos mails partent en texte seul : cette signature servira dans les mails mis en forme (⇧⌘T). »
- Tous les textes passent par le String Catalog (`localisation.md`).

## 13. Contrat, CLI, agent MCP

### Méthodes

| Méthode | Paramètres | Résultat | Droits |
| --- | --- | --- | --- |
| `import_signature` (nouvelle) | `html` (texte, 1 Mio au plus avant nettoyage), `files` : `[{staged, filename}]` (fichiers déposés dans `incoming.noindex`, référencés par le `src` du HTML) | `staged` (jeton), `preview` (HTML d'aperçu, images en `data:`), `text` (version proposée), `removed` (rapport), `remote` (URL des images distantes retirées), `warnings` (dont les logos peu visibles, section 6) | app, CLI |
| `get_signature` (nouvelle) | `account`, `addr` | `text`, `html` (aperçu, ou absent) | app, CLI |
| `update_account` | `signature_html` sur le compte et sur chaque identité : `{staged}` (un import), `{name}` (une signature existante), `""` (retirer), absent (inchangé) | inchangé | inchangé |
| `html_to_text` | `signature` (optionnel) : la signature texte qui remplace le marqueur | inchangé | inchangé |
| `update_draft` | | `signature.node`, `signature.before_block` (section 8) | inchangé |

- `import_signature` ne fait que préparer : le nettoyage, les fichiers et la version texte sont gardés dans un dossier temporaire du noyau sous le jeton. Rien n'est écrit dans `~/.config/nicemailer` avant `update_account`, qui écrit `signatures/<nom>.html` et ses images, puis `accounts.toml`, en une seule opération du point de vue de l'utilisateur. Un jeton non utilisé expire après un jour.
- C'est l'app (ou le CLI) qui lit les fichiers de l'utilisateur et les dépose dans `incoming.noindex` (`brouillons.md`, section 7) : le noyau ne lit rien hors de ses dossiers.

### Protocole de l'éditeur (`apps/editor/PROTOCOL.md`)

- `load` gagne `signature: {text, html?}`.
- Nouveau message `setSignature {text, html?}` : met à jour l'aperçu du nœud, ou le remplace par des paragraphes si `html` est absent (section 8).
- `replaceRange` accepte `node: true` ; un nouveau message `insertBlocks {beforeBlock, node | paragraphs}` insère la signature avant un bloc de premier niveau (section 8).
- La version du protocole est incrémentée.

### CLI

```
nicemailer account signature <compte> [--address <adresse>] --html <fichier.html> [--text <fichier.txt>]
nicemailer account signature <compte> [--address <adresse>] --remove-html
```

Les images sont lues à côté du fichier HTML, d'après les `src` relatifs. Les images distantes et `data:` sont refusées : le CLI les liste et n'enregistre rien. Les télécharger est une évolution prévue (section 3).

### Agent MCP

Les brouillons de l'agent reçoivent la signature comme les autres (création en texte, substitution à l'envoi). L'agent n'a aucune méthode pour modifier une signature, comme pour le reste des comptes (`rights.rs`).

## 14. Erreurs

| Code | Cas |
| --- | --- |
| `signature_html_too_large` | HTML de plus d'1 Mio à l'import, ou de plus de 64 Kio après nettoyage |
| `signature_image_too_large` | Image de plus de 128 Kio, ou ensemble de plus de 256 Kio |
| `signature_too_many_images` | Plus de 8 images |
| `signature_image_format` | Image qui n'est ni PNG, ni JPEG, ni GIF |
| `signature_image_dimensions` | Image de plus de 2 000 × 2 000 pixels |
| `signature_image_missing` | `src` qui nomme un fichier absent (fichier écrit à la main) |
| `signature_html_missing` | `signature_html` qui nomme une signature absente |
| `signature_name_invalid` | Nom hors de `[a-z0-9-]{1,64}` |
| `signature_staged_unknown` | Jeton d'import inconnu ou expiré |
| `signature_html_empty` | Rien ne reste après nettoyage |

`signature_image_dark` et `signature_image_light` (section 6) sont des avertissements, jamais des erreurs.

À l'import, ce sont des erreurs du contrat, traduites par `CoreReason.swift`. À la lecture d'un fichier, ce sont des avertissements de configuration, et l'adresse se replie sur sa signature texte.

## 15. Tests

- **Noyau, liste fermée** : chaque balise, attribut et propriété, gardés et retirés ; valeurs piégées (`url(`, `expression`, `\`, commentaires CSS, `javascript:` en entités, majuscules) ; commentaires conditionnels d'Outlook ; signatures typiques de générateurs, d'Outlook, de Gmail et d'Apple Mail, **réécrites avec des données inventées**, gardées comme fichiers de test avec le résultat attendu ; rapport de nettoyage ; dimensions ajoutées aux images ; limites.
- **Noyau, version texte** : tableaux à une et plusieurs colonnes, cellules vides, `alt`, liens `tel:` et `mailto:`, troncature.
- **Noyau, envoi** : substitution du marqueur ; marqueur falsifié (avec contenu, plusieurs, attributs en trop) ; expéditeur sans signature HTML, sans signature ; `multipart/related` avec et sans pièces jointes, avec et sans `Bcc`, mêmes `Content-ID` ; mode texte seul ; mise en forme réelle due à la seule signature ; taille ; relecture du MIME produit par `mail-parser`.
- **Noyau, images** : logo noir, gris foncé, blanc, coloré, sur fond transparent ; même logo opaque ; JPEG ignoré ; GIF à couleur transparente ; logo bicolore (cas connu de la moyenne) ; image de plus de 2 000 pixels refusée avant décodage ; `Content-ID` différents d'un mail à l'autre pour la même image, identiques entre les deux versions d'un même mail.
- **Noyau, brouillons** : changement d'expéditeur dans les cas de la section 8 et en texte seul ; insertion dans un brouillon mis en forme (réponse, transfert, nouveau mail, liste et citation au-dessus, texte qui a déjà un `-- `), index de bloc juste ; `is_blank` ; `ai_view` et segments ; réouverture d'un brouillon de Drafts avec `div.nm-signature`.
- **Noyau, configuration** : fichier absent, invalide ou trop lourd (avertissement et repli, `accounts.toml` accepté) ; surveillance du dossier ; `update_account` avec jeton, nom ou retrait ; suppression d'une signature importée qui n'est plus désignée, jamais d'une signature écrite à la main ; nom en collision.
- **Éditeur (Vitest)** : nœud atomique (sélection, suppression, annulation, sérialisation, rechargement idempotent) ; collage d'un marqueur refusé ; conversion `fromText` avec et sans signature HTML ; `setSignature` ; `replaceRange` avec `node` ; `insertBlocks`, et refus quand le nombre de blocs ne correspond plus.
- **Lecteur** : `div.nm-signature` replié dans la vue HTML et montré par `T` (`MailFrameTests`, scénario `signature-html-reader.uiscript`) ; chaque marqueur d'un autre client ajouté, sur un mail réécrit avec des données inventées ; `AppleMailSignature` qui contient du texte tapé n'est pas replié.
- **App, tests unitaires** : choix Texte et HTML, import collé et depuis un fichier (contre `FakeCore`), téléchargement des images distantes (contre un faux `URLSession`), note `compose.format`, `setSignature` au changement d'expéditeur.
- **App, scénario d'interface** (`signature-html.uiscript`) : import depuis un fichier de test, aperçu clair et sombre, enregistrement, réponse en mode mis en forme qui montre le nœud, changement d'expéditeur, `⇧⌘T`. Le presse-papiers du Mac n'est jamais touché par un scénario : le collage est vérifié par les tests unitaires. Instantanés en thème clair et sombre.
- **Rendu réel**, à la main avant la livraison : Gmail (web et iOS), Outlook (Windows et web), Apple Mail, HEY, Thunderbird, en thème clair et sombre. Résultats notés dans `docs/sending.md`.

## 16. Prototype et ordre de livraison

**Étape 0, prototype** : collage depuis Safari, Mail et un générateur en ligne (contenu du presse-papiers : `public.html` ou archive web, images présentes ou non) ; rendu du *shadow DOM* dans `EditorWebView` avec la politique de contenu ; un mail `multipart/related` construit à la main, lu dans Gmail et Outlook.

1. **Signature HTML sans images** : stockage, liste fermée, version texte, nœud, substitution, MIME `alternative`, réglages avec import par fichier, CLI.
2. **Images** : `multipart/related`, dimensions, `data:` et archives web à l'import, téléchargement des images distantes.
3. **Réouverture depuis Drafts**, repliage de `div.nm-signature` dans le lecteur, insertion dans un brouillon mis en forme, avertissement de logo peu visible, et les finitions des réglages (« Recalculer depuis le HTML », note `compose.format`).

Chaque étape met à jour `docs/` (`accounts.md`, `sending.md`, `editor.md`, `contract.md`, `configuration.md`), `apps/editor/PROTOCOL.md`, l'aide de l'app et `CHANGELOG.md`. À la fin, `configuration.md` (section 6), `reponse.md` (sections 2 et 4), `edition.md` (sections 5, 8, 10, 11, 14) `ia.md` (section 5) et `ui.md` (repliage) renvoient à ce document.
