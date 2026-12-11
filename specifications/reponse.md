# NiceMailer : répondre à un mail (v1)

Statut : validé pour la v1 (7 novembre 2026). Cette spécification décrit la première version de la réponse. Elle s'appuie sur `brouillons.md` (cycle de vie d'un brouillon, envoi), `dossiers.md` (« Répondre à une conversation », « Écrire à quelqu'un vaut décision Inbox ») et `ui.md` (contexte « edition »). Quand elle restreint ces documents, c'est le périmètre de la v1 qui est restreint, pas leurs règles : les parties écartées restent à faire.

## 1. Scénario

1. L'utilisateur lit un mail.
2. Il tape `r`. La réponse est adressée à tout le monde (équivalent de « répondre à tous »).
3. Une zone de saisie en texte seul remplace le lecteur. Aucune mise en forme n'est possible.
4. Le mail auquel il répond est cité sous la zone de saisie, de façon classique.
5. `⌘↩` envoie le mail.
6. La conversation est rangée selon les règles du workflow des dossiers.

## 2. Périmètre

| Dans la v1 | Plus tard |
| --- | --- |
| Réponse à tous (`r`) ; réponse à l'expéditeur seul (`R`), transfert (`F`), nouveau mail (`c`) ajoutés en novembre 2026 (section 4 bis) | |
| Texte seul, sans mise en forme | Mise en forme, HTML (`edition.md`, proposé) |
| Brouillon enregistré en local (table `draft`) | Copie dans Drafts sur le serveur, `append_draft`, conflits entre appareils (`brouillons.md`, sections 5 et 6) |
| Destinataires calculés par le noyau, puis lignes À, Cc et Cci éditables, objet éditable (ajoutés en novembre 2026, section 6) | |
| Rangement présélectionné par le noyau, affiché ; choix manuel à l'envoi par `⇧⌘↩` (ajouté en novembre 2026, section 8) | |
| Envoi par le spool, délai d'annulation de 5 s ; pièces jointes (ajoutées en novembre 2026, `brouillons.md` section 7) | Signature HTML (`signatures-html.md`, proposé) |
| Signature en texte brut par adresse d'expédition (ajoutée en décembre 2026, section 4, « Signature ») | |
| Copie dans Sent | Commande CLI `nicemailer reply` |
| Écrire à quelqu'un vaut décision Inbox | |
| Choix du compte d'envoi pour tout mail ; réponse depuis un autre compte à un mail d'un compte qui ne peut pas envoyer (ajoutés en novembre 2026, section 4 ter) | |

## 3. Le mail auquel on répond

`r` répond au **mail sous le curseur** du lecteur. À l'ouverture d'une conversation, c'est le dernier mail reçu, pas un mail de l'utilisateur. Dans la liste, sans lecteur ouvert, `r` répond au mail que le lecteur aurait mis en évidence.

Un mail d'un compte qui ne peut pas envoyer (compte d'archive importé d'un mbox, compte sans serveur SMTP dans `accounts.toml`, compte en lecture seule) reçoit sa réponse d'un autre compte (section 4 ter).

`r` ne fait rien (message dans la barre d'état) quand :

- aucun compte ne peut envoyer ;
- le mail est un brouillon, ou n'a pas encore de corps téléchargé (le corps est demandé en priorité, `r` fonctionne dès qu'il est arrivé).

**Brouillon existant.** S'il existe déjà un brouillon de réponse au même mail, `r` le rouvre au lieu d'en créer un second.

## 4. Préparation de la réponse (noyau)

Tout est calculé par le noyau (`create_draft(account, reply_to)`), conformément au principe « aucune logique métier côté Swift ». Les règles pures vivent dans `nm-core`.

### Adresse d'expédition

Les identités du compte sont son adresse principale puis celles d'`accounts.toml` (`configuration.md`, section 6). La première règle qui trouve une adresse l'emporte (`compose::choose_sender`, révisé en décembre 2026) :

1. **Un mail de l'utilisateur** (son From est une de ses identités) : cette adresse. Une relance part de l'alias d'où le mail est parti, et non de l'adresse principale.
2. **Un mail livré à un alias** : la première adresse de livraison (`message.delivered_to` : le `X-Original-To` du haut, puis le `Delivered-To` du haut, écrits par le serveur de réception, version 30 de la base) qui est une identité autre que l'adresse principale. C'est la seule trace d'un alias atteint en Cci, par une liste ou une redirection : il n'est alors ni dans To ni dans Cc.
3. **Une identité parmi les destinataires** (To, puis Cc), adresse principale d'abord.
4. **Un mail livré à une adresse principale** : ce compte (utile pour un compte d'archives, section 4 ter).
5. À défaut, l'adresse principale du compte.

La règle 2 ne fait confiance qu'à un alias : un serveur qui écrit la boîte plutôt que l'adresse visée (le `Delivered-To` de Gmail est toujours l'adresse principale) ne doit pas masquer un alias de la ligne To, que la règle 3 trouve. Seuls les en-têtes du haut comptent, écrits par le dernier serveur ; ceux du dessous ont été écrits en route, ou par l'expéditeur. Un mail enregistré avant la version 30 n'a pas d'adresse de livraison (`NULL`) et suit les règles 1, 3 et 5. Le nom affiché est celui de l'identité, ou à défaut celui du compte.

### Signature

Un brouillon commence avec la signature de son adresse d'expédition (`configuration.md`, section 6, « Signatures »), écrite par le noyau (`nm_core::signature`) : sous une ligne `-- ` (RFC 3676, 4.3), après les deux lignes vides du curseur, au-dessus de la citation d'une réponse ou du mail transféré, à la fin d'un nouveau mail. Un corps donné (restauré, ou tapé dans une proposition) est gardé tel quel.

**Changement d'expéditeur.** `update_draft` rend le changement (plage en unités UTF-16 du texte de l'éditeur, nouveau texte), sans l'enregistrer : l'éditeur l'applique comme une étape d'annulation, le curseur laissé où l'utilisateur écrit, puis l'enregistre à la pause suivante. Seule une signature restée telle que le brouillon l'a écrite est remplacée ; modifiée ou supprimée, elle est à l'utilisateur et n'est pas touchée. Une adresse sans signature retire l'ancienne avec sa ligne vide ; depuis une adresse sans signature, la nouvelle est insérée au-dessus de la citation, sauf si le texte a déjà un `-- ` de l'utilisateur. Dans un brouillon mis en forme, la signature est remplacée ou retirée, jamais insérée : le texte de ses blocs n'a pas de `>` pour trouver la citation. L'app n'applique le changement que si l'éditeur tient encore le texte enregistré.

Un nouveau mail qui ne contient que sa signature est « laissé vide » (section 3) : abandonné, pas gardé dans Drafts.

### Destinataires (réponse à tous)

1. **À** : les adresses de `Reply-To` si l'en-tête est présent, sinon l'expéditeur (`From`).
2. **Cc** : les destinataires du mail (To puis Cc).
3. **Réponse à son propre mail.** Si l'expéditeur est une adresse du compte, la réponse reprend les destinataires du mail : À reçoit son To, Cc son Cc. C'est une relance, pas une réponse à soi-même.
4. Sont retirées : les adresses du compte (adresse principale et identités), les doublons (comparaison sans tenir compte de la casse ; une adresse présente dans À n'est pas répétée dans Cc), les adresses invalides.
5. Si À est vide après ce filtrage (mail envoyé uniquement à soi-même), la première adresse de Cc passe dans À. S'il ne reste personne, la réponse est adressée à l'expéditeur, même si c'est une adresse du compte.

Les noms affichés sont repris des en-têtes. Aucune adresse n'est ajoutée en Cci.

### Objet

L'objet du mail, précédé de `Re: `. Le préfixe n'est pas ajouté si l'objet commence déjà par un préfixe de réponse (`Re:`, `RE:`, `re:`, `Aw:`, `AW:`, `Sv:`, `Réf. :`…, suivis ou non d'un numéro comme `Re[2]:`) : on ne les empile jamais. Un objet vide donne `Re: `.

### En-têtes de conversation

- `In-Reply-To` : le `Message-ID` du mail auquel on répond.
- `References` : les `References` de ce mail (ou, à défaut, son `In-Reply-To`), suivies de son `Message-ID`. La liste est bornée aux 20 derniers identifiants, en gardant toujours le premier (la racine de la conversation).
- Un mail sans `Message-ID` donne une réponse sans `In-Reply-To` : elle ne range alors rien (`dossiers.md`, « Répondre à une conversation »). Elle reste liée à la conversation localement par `reply_to_message_id`.

### Corps et citation

Le corps initial est : une ligne vide (où se place le curseur), une ligne vide, la ligne d'introduction, puis le texte cité. La réponse est donc **au-dessus de la citation**.

- **Ligne d'introduction**, dans la langue de l'app (le client la passe au noyau) : « Le 7 nov. 2026 à 10:12, Alice Martin <alice@exemple.fr> a écrit : », en anglais « On Nov 7, 2026, at 10:12, Alice Martin <alice@exemple.fr> wrote: ». La date est celle du mail, dans le fuseau du Mac.
- **Texte cité** : la partie `text/plain` du mail ; à défaut, le texte que le lecteur tire du HTML. Chaque ligne est précédée de `> ` ; une ligne déjà citée reçoit `>` sans espace (`>> `). Les lignes vides deviennent `>`. Les espaces de fin de ligne sont retirés.
- **Limite** : au-delà de 1 000 lignes, la citation est tronquée et se termine par `> […]`. Une citation énorme ralentirait l'éditeur sans servir personne.

La citation fait partie du texte éditable : l'utilisateur peut la raccourcir ou écrire entre les lignes citées.

## 4 bis. Répondre à l'expéditeur, transférer, écrire (ajouté en novembre 2026)

- **`R` : réponse à l'expéditeur seul.** Comme `r` (même mail visé, même adresse d'expédition, objet, citation), mais À reçoit `Reply-To` ou, à défaut, l'expéditeur ; une réponse à son propre mail va à son À. Jamais de Cc (`compose::reply_sender`). Une réponse déjà commencée au même mail est rouverte, quelle que soit sa sorte : une seule réponse par mail.
- **`F` : transfert.** Aucun destinataire (les touches vont à la ligne À), l'objet précédé de `Fwd: ` (sauf préfixe de transfert déjà présent : `Fwd:`, `Fw:`, `TR:`, `WG:`, `RV:`…), puis deux lignes vides, le bloc qui présente le mail transféré, écrit par l'app dans sa langue (« ---------- Message transféré --------- », De, Date, Objet, À, Cc), une ligne vide et le texte du mail **tel quel**, non cité par `>`. Les fichiers du mail (pas ses images insérées) sont repris, lus dans son brut et gardés dans `outgoing.noindex` comme des pièces jointes ajoutées ; ceux qui ne peuvent l'être (mail sans brut) sont nommés dans la barre d'état, et le texte part quand même. Un transfert n'est pas une réponse : pas d'`In-Reply-To`, rien n'est rangé (`dossiers.md`), `⇧⌘↩` le dit. Le transfert lie le brouillon au mail par `draft.forward_of_message_id` ; un second `F` sur le même mail le rouvre.
- **`c` : nouveau mail**, dans le contexte navigation, depuis la liste ou un mail. Il part du compte de la vue (dans la vue de tous les comptes, celui du mail sélectionné ; sinon, le premier compte d'`accounts.toml` qui peut envoyer), de son adresse principale. Tout est vide ; les touches vont à À. **Laissé vide** (aucun destinataire, objet, texte ni fichier), Échap l'abandonne au lieu de le garder dans Drafts (« Mail vide abandonné »).
- **Quarantine** refuse `R` et `F` comme `r` : on range d'abord.
- **Échap avec un texte qui n'est pas une adresse** dans une ligne de destinataires laisse le brouillon ouvert, pour corriger plutôt que perdre.
- `z` après `⌘⎋` recrée un transfert ou un nouveau mail avec son texte, comme une réponse.

## 4 quater. App de mail par défaut et liens `mailto:` (ajouté en décembre 2026)

NiceMailer peut être l'app de mail du Mac : celle qu'ouvrent les liens `mailto:` de toutes les apps (une page web, un PDF, une note). Le bundle déclare le schéma `mailto`, ce qui fait apparaître NiceMailer parmi les apps de mail que propose macOS. Le choix reste celui de l'utilisateur :

- **Menu de l'app** : « Faire de NiceMailer l'app de mail par défaut… ». macOS demande confirmation dans sa propre fenêtre ; la barre d'état dit ensuite ce qui a été choisi (« est maintenant », « est déjà », « n'a pas changé »). L'app ne choisit jamais seule.
- Ou les réglages de Mail : Général › Lecteur de courrier par défaut.

**Un lien `mailto:`** (RFC 6068), reçu de macOS, cliqué dans un mail ou donné par un désabonnement par mail, ouvre un **nouveau mail dans NiceMailer**, jamais confié au système (qui ouvrirait une autre app, ou reviendrait ici). C'est le nouveau mail de `c` (même compte), avec le texte du lien, ses destinataires À, Cc et Cci lus comme s'ils étaient tapés (ce qui n'est pas une adresse reste dans sa ligne, à corriger) et son objet. Les touches vont au texte s'il y a un destinataire, sinon à la ligne À.

- **Seuls les destinataires, l'objet et le texte sont repris.** Tout autre champ est ignoré et nommé dans la barre d'état (« Ignoré dans le lien : attach ») : surtout `attach=`, que certains clients suivent, et qui permettrait à une page web de joindre un fichier du Mac à un mail envoyé sans regarder ; `from`, `in-reply-to` et les autres aussi : le compte d'envoi est choisi par l'app, jamais par un lien.
- Un saut de ligne dans l'objet ou les adresses devient une espace (un lien n'écrit pas d'en-tête) ; le texte garde ses lignes. Un « + » reste un « + ». Le texte est coupé à 100 000 caractères, l'objet et les adresses à 2 000.
- **Un seul mail à la fois** : un lien reçu pendant l'écriture d'un mail ne le remplace pas ; la barre d'état demande de le terminer ou de le fermer d'abord.
- **Reçu avant que le noyau réponde** (le lien a lancé l'app) : ouvert une fois connecté, comme un lien profond.

## 4 ter. Le compte d'envoi (ajouté en novembre 2026)

**Tout mail peut partir de n'importe quel compte actif**, c'est-à-dire d'un compte qui peut envoyer : déclaré dans `accounts.toml`, avec `[smtp]`, pas en lecture seule (avec `NICEMAILER_FAKE_NETWORK`, aussi les comptes que le fichier ne déclare pas). Le choix porte sur une adresse : l'adresse principale d'un compte ou l'une de ses identités.

- **Choisir.** Dans la zone de réponse, `⌥⌘F` ou un clic sur la ligne « De » ouvre « Envoyer depuis » : toutes les adresses des comptes qui peuvent envoyer, compte par compte dans l'ordre des comptes, l'adresse principale puis les identités, avec la clé du compte (« Moi <moi@x.fr> · perso »). Les touches `1` à `9` puis les lettres choisissent, un clic aussi ; l'adresse actuelle est marquée ; Échap revient au texte. Avec une seule adresse, rien à choisir : la barre d'état le dit. Le panneau s'affiche **à la place de la ligne « De »**, en haut du mail (ajouté en novembre 2026) : la question se lit là où est l'adresse qu'elle change, et non dans un coin de la fenêtre comme les autres questions.
- **Enregistré dans le brouillon.** Le choix part avec la pause de frappe suivante (`update_draft` avec `from`) ; le noyau vérifie que le compte peut envoyer et que l'adresse est la sienne, et reprend le nom que lui donne `accounts.toml`. Il est gardé par Échap, par l'annulation d'un envoi (`z`), et rouvert par `r`.
- **Le mail d'un compte qui ne peut pas envoyer.** `r`, `R` et `F` ne sont plus refusés : le noyau prépare la réponse depuis le premier compte, dans l'ordre des comptes, dont une adresse figure parmi les destinataires du mail (To, puis Cc), avec cette adresse ; à défaut, depuis le premier compte qui peut envoyer, avec son adresse principale (`compose::choose_sender`). La barre d'état le dit : « Ce compte ne peut pas envoyer : depuis moi@travail.fr · travail · ⌥⌘F pour changer ». `c` dans la vue d'un tel compte écrit depuis le premier compte qui peut envoyer.
- **Où vont les choses.** Le brouillon reste dans le compte du mail auquel il répond : sa conversation, sa ligne de Drafts, sa copie dans le Drafts de ce serveur s'il en a un. Le compte qui envoie est noté dans `draft.send_account_id` (NULL quand c'est celui du brouillon). À l'envoi, l'action `send` est mise en file sur le compte qui envoie : son serveur SMTP envoie, le mail devient une ligne de son dossier Sent et est copié dans le Sent de son serveur (section 9). La conversation à laquelle on répond est rangée dans son propre compte, selon la section 8 (un mail d'archive est dans Archive : il y reste). Les adresses des deux comptes sont retirées des destinataires.
- **Un nouveau mail va dans le compte qui l'envoie** (ajouté en novembre 2026). Il ne répond à aucune conversation, et le compte où il a été commencé (celui de la vue, au moment de `c`) n'était qu'un défaut : quand son expéditeur passe à une adresse d'un autre compte, le brouillon devient celui de ce compte. Sa ligne de Drafts et sa copie sur l'ancien serveur disparaissent, et la fermeture suivante l'écrit dans le Drafts du nouveau compte. Une réponse et un transfert restent dans le compte de leur mail.
- Le `Message-ID` du brouillon, formé sur l'adresse d'expédition de départ, ne change pas avec l'expéditeur : ses copies dans Drafts sont retrouvées par lui.

## 5. Brouillon (v1)

La v1 applique la section 4 de `brouillons.md` sans le serveur :

- **Proposition, puis création** (modifié en novembre 2026) : `r` (comme `R`, `F`, `c`) ouvre l'écran sur une proposition du noyau, `prepare_draft`, qui calcule l'adresse d'expédition, les destinataires, l'objet et le corps initial sans rien écrire : l'écran s'ouvre sans attendre l'écriture en base, que la synchronisation ou un import occupent parfois des secondes. La proposition n'a pas d'identifiant (`id` 0). `create_draft` crée la ligne `draft` (avec un `Message-ID` neuf, `reply_to_message_id`, et le texte tapé comme corps) quand il y a quelque chose à garder : la première pause de frappe, un fichier joint, l'envoi. Une proposition quittée sans rien écrire (Échap, `⌘⎋`) ne laisse rien ; la barre d'état dit « Rien d'écrit : aucun brouillon gardé ». Si un autre client a créé entre-temps la réponse au même mail, `create_draft` la renvoie, et le texte tapé ici la remplace à la sauvegarde suivante.
- **Rédaction** : le client envoie le corps (`update_draft`) à chaque pause de frappe (0,5 s sans frappe), et à la sortie de la zone de saisie. La révision protège contre l'écrasement (`brouillons.md`, section 8).
- **Échap** : ramène au mail, et garde le brouillon. Le prochain `r` sur ce mail le rouvre (section 3).
- **Abandon** : `⌘⎋` (`⌘⌫` jusqu'en novembre 2026, rendu au champ de texte, `edition.md`, section 7) dans la zone de saisie abandonne le brouillon (`discard_draft`) et ramène au mail. `z` le restaure, avec son texte, tant que l'app n'a pas été quittée : l'app garde le texte abandonné et le propose de nouveau (`prepare_draft` avec `body`), écrit à la pause suivante avec un nouveau `Message-ID`.
- **Plantage** : le brouillon est en base à la dernière pause de frappe ; rien n'est perdu au-delà de 0,5 s de frappe. Une proposition sans frappe n'a rien à perdre : le noyau la recalcule au prochain `r`.

**Fermeture : le dossier Drafts** (ajouté après la v1, novembre 2026). Échap ferme le brouillon (`close_draft`) : il devient une ligne du dossier Drafts, complète, dans la conversation du mail auquel il répond, et une action `append_draft` le copie dans le dossier Drafts du serveur (`brouillons.md`, sections 4 et 5). Le noyau qui redémarre ferme de même les brouillons modifiés depuis leur dernière copie. Dans Drafts, `r` ou Entrée rouvre le brouillon, et un clic sur le brouillon affiché à droite aussi (novembre 2026 ; le pointeur y prend la forme d'insertion de texte et une infobulle le dit). Le texte d'un brouillon ne se sélectionne donc pas dans le lecteur, mais dans l'éditeur une fois rouvert. Envoyé ou abandonné, il quitte Drafts, ici et sur le serveur. Des modifications faites ailleurs (section 6 de `brouillons.md`), seuls les cas simples sont traités : copie supprimée ou envoyée ailleurs. Les brouillons écrits sur le téléphone restent en lecture seule. Le détail est dans `docs/sending.md`, « Drafts ».

## 6. Écran de réponse

La zone de réponse **remplace le lecteur**, dans la même fenêtre. De haut en bas :

1. **De** : adresse d'expédition, suivie de la clé du compte qui envoie ; modifiable par `⌥⌘F` ou un clic (section 4 ter).
2. **À**, **Cc** et **Cci** : une étiquette par adresse, qui passent à la ligne quand la largeur est remplie. Cci n'est affichée que si elle a des adresses, ou si `⌥⌘B` ou le bouton **Cci** au bout de la ligne Cc l'a ouverte. Ce bouton, encadré comme les commandes de la réponse (filet, infobulle qui dit ce qu'un clic fait : afficher la ligne, la masquer, ou qu'elle reste affichée), la masque à nouveau tant qu'elle est vide ; une ligne Cci qui contient une adresse reste affichée, pour qu'un mail ne parte jamais vers un destinataire que l'écran ne montre plus.
3. **Objet**, modifiable.
4. **Rangement** : où va la conversation après l'envoi, présentée comme les autres lignes (titre « Rangement », valeur « Archive », « Waiting », « Todo », ou « reste où elle est » ; pour un nouveau mail « reste dans Sent »). Absente quand rien ne peut être rangé : transfert, conversation hors de l'Inbox, Todo et Waiting (section 8). Un clic, `⌥⌘R`, ou Retour ou Espace quand Tab l'a atteinte (après l'objet et les fichiers, avant le texte) ouvre à sa place le choix de `⇧⌘↩`, **sans envoyer**. Quand la ligne a le focus (elle n'a pas de curseur pour le montrer), sa valeur est encadrée de la couleur d'accent, suivie de l'indication discrète « ↩ pour changer · ou la touche d'un dossier » ; sur la ligne, `a`, `w`, `t`, `s` choisissent directement. Échap garde le rangement. Ajoutée en décembre 2026 : choisir le rangement ne doit plus obliger à envoyer dans le même geste.
5. **La zone de saisie** : le composant d'édition de `edition.md`, en texte seul (police à chasse fixe de l'app) ou mis en forme, retour à la ligne visuel à la largeur de la zone, sans coupure dans le texte. Le curseur est en tête.

La barre d'état affiche le mode `EDT` (contexte « edition » de `ui.md`), et la ligne du titre rappelle les commandes ci-dessous.

**Les commandes se cliquent** (novembre 2026) : envoyer, envoyer puis…, joindre, expéditeur, format, garder, abandonner. Elles ont leur propre ligne, sous l'objet, quelle que soit la place : sept boutons ne partagent pas une ligne avec un objet en cours de frappe, qui les ferait sauter d'une ligne à deux. Un objet encore vide est remplacé par « (sans objet) », en gris, plutôt que de laisser la première ligne vide. Chacune est un petit bouton qui montre sa touche puis son nom, dans un cadre fin arrondi comme les boutons de la ligne du titre du lecteur (`layout.row_radius`, carré en geek) : le cadre dit qu'on peut cliquer. Le pointeur au-dessus le remplit, comme un bouton de barre d'outils, et une infobulle explique la commande en une phrase. Un clic fait exactement ce que fait la touche (un seul code pour les deux), et la touche montrée suit `keymap.toml`. La touche reste affichée dans tous les thèmes, même avec `window.key_hints = false` : sur cette ligne, le rappel des touches est la raison d'être des boutons. Échap s'y écrit comme partout ailleurs dans l'app (« esc », comme dans « ⌘esc » d'abandonner). Quand la ligne est trop étroite pour leurs mots (lecteur étroit, police large, thème avec beaucoup de place autour du titre), chaque bouton n'affiche plus qu'une icône qui dit sa fonction (un avion en papier pour envoyer, un trombone pour joindre, une corbeille pour abandonner…), et non sa touche : une touche seule ne dit pas ce qu'elle fait. L'infobulle donne alors la phrase et la touche.

Le texte est un champ de texte standard du Mac (`edition.md`, novembre 2026 ; il était édité par l'app elle-même) : ses touches, sa souris, ses intégrations sont celles du Mac.

Raccourcis de la zone de réponse (contexte « edition » de `ui.md`) :

| Touche | Effet |
| --- | --- |
| `⌘↩` | Envoyer, avec le rangement affiché |
| `⇧⌘↩` | Choisir le rangement, puis envoyer (section 8) |
| `⌥⌘F` | Choisir l'adresse, donc le compte, d'envoi (section 4 ter) |
| `Échap` | Revenir au mail, garder le brouillon |
| `⌘⎋` | Abandonner le brouillon |

Les touches d'une lettre (navigation, dossiers) sont du texte tapé dans ce contexte : aucune ne déclenche de commande.

Un envoi refusé (`⌘↩` sans destinataire, compte sans SMTP) laisse la zone ouverte et affiche la raison dans la barre d'état.

### Édition des destinataires et de l'objet (ajoutée en novembre 2026)

- **Champs.** Les touches vont à un champ à la fois : À, Cc, Cci (si affichée), Objet, texte. `⇥` passe au suivant, `⇧⇥` au précédent, en boucle. Dans le texte, `⇥` reste du texte (une tabulation) et `⇧⇥` remonte à l'objet. Un clic sur une ligne lui donne les touches. Le libellé du champ actif est de la couleur d'accent. À l'ouverture d'une réponse, les touches vont au texte.
- **Édition** (novembre 2026). Chaque champ répond aux raccourcis d'édition de macOS. L'objet et la ligne d'adresse : `⌥←` `⌥→` par mot, `⌘←` `⌘→` aux extrémités, Maj avec chacun sélectionne (`⇧⌥←` le mot précédent, encore le précédent), `⌘A` sélectionne la ligne (et non tous les mails de la liste), `⌘C` `⌘X` `⌘V`. Le texte : en plus, `⌥↑` `⌥↓` vont au début ou à la fin du paragraphe, puis du précédent ou du suivant à chaque pression, si bien que `⇧⌥↓` sélectionne plusieurs paragraphes.
- **Saisie d'une adresse.** Une ligne de destinataires a les touches d'édition d'un champ de texte (`LineEdit`). `↩`, `,` ou `;` font une adresse du texte tapé ; `⇥`, un clic ailleurs, `⌘↩` ou Échap aussi. Le texte est lu par le noyau (`parse_addresses`, `compose::parse_address_list`) : `alice@x.fr`, `Alice <alice@x.fr>`, `"Dupont, J." <j@x.fr>`, `Alice Martin alice@x.fr`, `mailto:`, séparés par virgules, points-virgules ou retours à la ligne. Ce qui n'est pas une adresse reste dans la ligne, qui reprend les touches, avec « Pas une adresse : … » dans la barre d'état. Un `⌘V` est lu aussitôt : une liste collée devient des adresses.
- **Une adresse n'est qu'à un endroit.** Une adresse déjà dans À, Cc ou Cci n'est pas ajoutée une seconde fois (« Déjà destinataire »). Le noyau le vérifie aussi à l'enregistrement (`compose::clean_recipients`), qui refuse une adresse invalide (`INVALID_PARAMS`), et borne le nombre de destinataires à 500.
- **Corriger.** `⌫` dans une ligne vide reprend la dernière adresse dans la ligne, **sélectionnée** (comme un champ macOS atteint par `⇥`, `LineEdit.selectedAll`) : un second `⌫` l'efface d'un coup, ce qui est tapé la remplace, et `←` ou `→` en fait un texte ordinaire dont on corrige les lettres (amélioré en novembre 2026 : elle revenait avec le curseur à la fin, et l'effacer demandait de supprimer chaque caractère). Un **clic sur une adresse** la reprend de la même façon, où qu'elle soit dans les trois lignes, sans avoir à reprendre toutes celles qui la suivent ; ce qui était tapé dans la ligne devient d'abord une adresse, comme pour un clic ailleurs, et n'est donc jamais perdu.
- **Suggestions.** Dès la première lettre, le noyau propose jusqu'à 8 adresses (`suggest_recipients`) : celles dont l'adresse, le domaine, le nom ou un mot du nom commence par le texte tapé. **Classement** (revu en novembre 2026, qui ne regardait que le nombre de mails) : d'abord par date du dernier mail qu'on leur a écrit, par tranches — cette semaine, ce mois, ce trimestre, cette année, plus anciennement, jamais écrit —, puis, dans chaque tranche, par nombre de mails écrits, puis par nombre de mails reçus. On n'écrit pas aux mêmes personnes d'une année sur l'autre : l'adresse du correspondant de ce matin passe avant celle d'un échange nourri mais clos. Des tranches plutôt qu'un score qui décroît chaque jour : l'ordre d'une liste à laquelle on répond par `↓` et `↩` doit être prévisible et tenir d'un jour sur l'autre. Les mails reçus sont comptés mais pas datés : lire la date de chacun doublait le temps d'une suggestion (`suggest_recipients`), et ce qui compte est la date à laquelle on a **écrit**. Jamais un expéditeur banni, une adresse d'un compte, ni une adresse déjà destinataire. `↓` `↑` choisissent, `↩` ou un clic prend la suggestion, Échap ferme la liste (un second Échap quitte la réponse). Le carnet d'adresses du Mac n'est pas encore consulté (`docs/todo.md`).
- **Objet.** Une ligne de texte ; `↩` passe au texte. Il est enregistré sur une ligne, sans caractère de contrôle, 998 caractères au plus (`compose::clean_subject`).
- **Enregistrement.** À la pause de frappe, comme le texte : `update_draft` ne reçoit que ce qui a changé (le corps, une liste entière de destinataires, l'objet), en une seule révision.
- **Envoi.** `⌘↩` fait d'abord une adresse du texte encore tapé dans une ligne ; s'il n'en est pas une, l'envoi n'a pas lieu. Sans aucun destinataire, il est refusé.

## 7. Envoi

### Mise en file et délai d'annulation

`⌘↩` appelle `send_draft(id)`, sans `after_send` : le noyau applique la présélection (section 8).

1. Le noyau enregistre le dernier corps, passe le brouillon à `sending` (il n'est plus modifiable), construit le MIME final et met en file une action `send` dont `date_run_after` est **maintenant + 5 s**.
2. L'app revient aussitôt au mail. La barre d'état affiche « Envoi dans 5 s · z pour annuler ».
3. **Annulation** : `z` pendant le délai appelle `cancel_send(id)`. L'action passe à `cancelled`, le brouillon revient à `editing`, et la zone de réponse se rouvre avec son texte. Après le délai, ou si l'action a déjà commencé, `cancel_send` est refusé (`SEND_ALREADY_STARTED`) : le mail est parti ou en train de partir.
4. **Plantage pendant le délai** : l'action est en base ; au redémarrage, elle part normalement. Un envoi décidé n'est pas perdu.

Le délai est un réglage (`compose.undo_send_seconds`, de 0 à 30, 5 par défaut). À 0, il n'y a pas d'annulation.

### Format du mail

- `text/plain; charset=utf-8; format=flowed` (RFC 3676), en `quoted-printable` si le texte contient autre chose que de l'ASCII ou des lignes de plus de 998 octets, sinon en `7bit`.
- Les lignes sont coupées à 72 caractères **à l'envoi seulement**, par des espaces de fin de ligne (`format=flowed`) : le texte tapé n'est jamais modifié. Les lignes citées (`>`) gardent leur préfixe sur chaque morceau. Une ligne qui se termine par une espace dans le texte d'origine voit cette espace retirée (sinon elle serait lue comme une ligne coupée).
- En-têtes : `From`, `To`, `Cc` (si non vide), `Subject`, `Date` (heure locale, RFC 5322), `Message-ID` (le `Message-ID` stable du brouillon, `<uuid@domaine-de-l-adresse-d-expédition>`), `In-Reply-To`, `References`, `MIME-Version`, `User-Agent: NiceMailer/<version>`. Les noms et l'objet non ASCII sont encodés (RFC 2047).
- Jamais d'en-tête `Bcc` dans le message envoyé. **Cci et traçabilité** : la copie que garde l'utilisateur (stockage brut, ligne et copie dans Sent, copie dans Drafts) porte l'en-tête `Bcc`, pour savoir à qui le mail est parti. Le noyau construit donc deux versions du MIME, de même `Message-ID` : sans `Bcc` pour SMTP, avec `Bcc` pour les copies. Sans Cci, ce sont les mêmes octets, et l'action `send` ne les porte qu'une fois.

### SMTP

- Le serveur est celui de `[accounts.<clé>.smtp]` du compte qui envoie (`configuration.md`, section 4 ter). Sécurité `tls` (465), `starttls` (587) ou `none` (25, refusé hors `localhost`, comme pour IMAP).
- **Mot de passe** : l'élément `smtp:<clé>` du trousseau s'il existe, lié au serveur SMTP comme l'est celui d'IMAP ; sinon le mot de passe IMAP du compte (`imap:<clé>`), **seulement si le serveur SMTP est le serveur IMAP ou du même domaine organisationnel** (`smtp.gmail.com` et `imap.gmail.com`). Sans cette règle, un `accounts.toml` modifié pour diriger `[smtp]` ailleurs enverrait le mot de passe IMAP à ce serveur. Ailleurs, l'envoi est refusé avec un message qui demande `nicemailer account password <clé> --smtp`.
- **Identifiant** : `username` de la section `smtp`, sinon l'adresse du compte.
- Authentification `AUTH PLAIN` ou `LOGIN`, après TLS seulement.
- Enveloppe : `MAIL FROM` = adresse d'expédition, `RCPT TO` = tous les destinataires (À, Cc, Cci).
- **Taille** : si le serveur annonce `SIZE` et que le message la dépasse, l'envoi échoue définitivement sans être tenté.

### Résultat de l'envoi

| Ce qui arrive | Effet |
| --- | --- |
| Le serveur accepte (`250` après `DATA`) | Suite de l'envoi (ci-dessous), action `done` |
| Erreur temporaire : connexion, délai, réponse `4xx` | Nouvelle tentative avec le délai croissant du spool (`docs/spool.md`) ; le brouillon reste `sending` |
| Erreur définitive : `5xx`, authentification refusée, taille, 8e échec temporaire | Action `reverted`, le brouillon revient à `editing`, événement `SendFailed {draft_id, reason}`. L'app le dit dans la barre d'état ; le prochain `r` sur le mail rouvre le brouillon avec le texte |
| Certains destinataires refusés (`RCPT TO` en `5xx`), d'autres acceptés | Envoi aux destinataires acceptés ; l'événement `SendPartial {draft_id, refused}` liste les autres. Ne pas envoyer du tout pénaliserait les bons destinataires pour une faute de frappe sur un seul |

**Hors ligne** : l'action attend, avec les mêmes délais. Le brouillon reste `sending` et n'est pas modifiable ; `cancel_send` est accepté tant que l'action n'est pas en cours (`queued`).

### Après l'acceptation

Dans cet ordre, chaque étape pouvant être rejouée après un plantage :

1. **Copie dans Sent** (section 9).
2. **Ligne `message`** du mail envoyé, dans le dossier Sent, rattachée à la conversation du mail auquel on répond ; le MIME envoyé est écrit dans le stockage brut (`brouillons.md`, section 9).
3. **Rangement** de la conversation (section 8).
4. **Décision Inbox** pour les destinataires (section 10).
4 bis. **Mail répondu** (ajouté en novembre 2026) : le mail auquel on répond reçoit le drapeau `\Answered`, en base et sur le serveur par le spool, comme le font Mail et Thunderbird : les autres logiciels de mail le montrent, et le critère « répondus » le voit (`ui.md`). Rien pour un transfert ou un nouveau mail, ni pour un mail d'un compte en lecture seule. Avant, rien ne le marquait. Il est aussi marqué **lu** (`\Seen`, de la même façon) s'il ne l'était pas (décembre 2026) : répondre à un mail, c'est l'avoir lu. Avant, `r` tapé juste après le clic remplaçait le lecteur avant la seconde au bout de laquelle l'app marque un mail lu, et le mail répondu restait non lu. Pas de ligne d'historique pour ce marquage, comme pour `\Answered` : la ligne `send` dit la réponse.
5. **Suppression** de la ligne `draft`.
6. Ligne `send` dans `audit_log`, événement `DraftSent {draft_id, message_id}`.

Les étapes 2 à 5 sont faites dans une seule transaction.

**Double envoi** : avant d'envoyer, une action rejouée après un plantage cherche le `Message-ID` dans Sent. S'il y est, le mail est considéré comme envoyé et seules les étapes 2 à 6 sont faites. La limite décrite dans `brouillons.md` (plantage entre l'acceptation SMTP et la copie dans Sent) demeure.

## 8. Rangement après l'envoi

La règle est celle de `dossiers.md`, « Répondre à une conversation ». Le choix manuel a été ajouté après la v1 (novembre 2026, fin de section). La présélection :

| Dossier de la conversation | Rangement |
| --- | --- |
| Inbox | Archive |
| Inbox, revenue de Waiting (`$NmWasWaiting`) | Waiting |
| Inbox, revenue de Todo (`$NmWasTodo`) | Todo |
| Todo | Archive |
| Waiting | Waiting (rien n'est déplacé) |
| Newsletter, Paperwork, Archive, Quarantine, autres | Reste en place |

- La présélection est calculée par le noyau (`nm-core`) et exposée au client : `ThreadSummary.reply_target`, et dans le résultat de `create_draft` pour l'affichage de la ligne « Rangement ». Elle est **recalculée à l'envoi** : la conversation a pu changer de dossier pendant la rédaction.
- Le rangement se fait **après l'acceptation SMTP** : un envoi qui échoue ou qui est annulé ne range rien.
- C'est une commande ordinaire de déplacement de conversation (`move_thread`), avec la source du client qui a envoyé, une ligne `move` dans `audit_log` qui cite le mail envoyé, et le retrait des marques `$NmWasTodo` et `$NmWasWaiting`.
- **Annulation** : la barre d'état affiche « Envoyé · rangé dans Archive · z pour annuler ». `z` annule le **rangement**, pas l'envoi (le mail est parti). Le jeton d'annulation est porté par l'événement `DraftSent`.
- Une réponse sans `In-Reply-To` (mail d'origine sans `Message-ID`) ne range rien.

### Choix manuel (`⇧⌘↩`)

- `⌘↩` envoie avec le rangement affiché. `⇧⌘↩` ouvre un petit menu « Envoyer, puis ranger la conversation dans » : `a` Archive, `w` Waiting, `t` Todo, puis, séparée, `s` « la laisser où elle est ». Chaque dossier y a sa touche et son nom de Réglages > Dossiers (la touche du menu `;`, `[folder_names]`) ; si l'un d'eux a pris `s`, l'option passe sur `l`. La présélection y est marquée. La touche choisie envoie aussitôt ; un clic sur une ligne aussi. Échap revient au texte sans rien envoyer. Le menu s'affiche **dans les en-têtes du mail**, à la place de la ligne « Rangement » qu'il change (ajouté en novembre 2026), comme « Envoyer depuis » prend la place de la ligne « De » : les deux questions de l'écriture se lisent là où est ce qu'elles changent, et non dans le coin de la fenêtre où s'affichent les autres questions.
- Le menu est proposé quand le noyau propose un rangement (`after_send_target` présent : conversation dans Inbox, Todo ou Waiting) et pour un **nouveau mail** (ci-dessous). Ailleurs — un transfert, une réponse à une conversation rangée ailleurs — `⇧⌘↩` le dit dans la barre d'état et n'envoie rien.
- **Le choix explicite l'emporte** sur la présélection recalculée à l'envoi. Il ne déplace pourtant jamais une conversation sortie entre-temps d'Inbox, Todo et Waiting (archivée ailleurs, par exemple) : rien n'est rangé, comme pour la présélection.
- Le choix est **enregistré dans le brouillon** (`draft.after_send`) : un envoi annulé par `z` rouvre la réponse avec lui (« Rangement   Waiting »), et `⌘↩` l'applique. Un nouveau `⇧⌘↩` ou un choix sur la ligne « Rangement » (enregistré aussitôt par `update_draft`, `after_send`) le remplace.
- **Option « la laisser où elle est »** (`stay`, d'abord marquée « essai », mention retirée en décembre 2026), visible seulement dans ce menu et celui de la ligne « Rangement » : la réponse part, les destinataires reçoivent leur décision (section 10), mais la conversation n'est pas touchée : aucun déplacement, et les marques `$NmWasTodo` / `$NmWasWaiting` restent (ce n'est pas une commande sur la conversation). Elle sert la réponse qui laisse la conversation à traiter dans l'Inbox. À évaluer à l'usage : à garder, à retirer, ou à intégrer à `dossiers.md`.

### Nouveau mail (ajouté en novembre 2026)

Un nouveau mail ne répond à aucune conversation : il n'y a rien à ranger au moment de l'envoi, mais le mail écrit forme lui-même une conversation, et l'utilisateur veut souvent le suivre (une demande dont il attend la réponse va dans Waiting, un mail à reprendre dans Todo).

- `⇧⌘↩` propose donc le même menu, titré « Envoyer, puis ranger ce mail dans » : `a` Archive, `w` Waiting, `t` Todo, puis, séparée, `s` « le laisser dans Sent ». La présélection est `s` : sans choix, `⌘↩` laisse le mail dans Sent, comme avant.
- Le rangement choisi s'applique **au mail envoyé lui-même** : sa copie quitte Sent pour le dossier choisi, ici et sur le serveur, exactement comme un déplacement donné depuis Sent sur une conversation qui n'a rien d'autre (`dossiers.md`, « Cibles proposées »). Le choix est enregistré dans le brouillon (`draft.after_send`) comme pour une réponse.
- Il est fait **après la copie dans Sent** (fin de la phase `append`, même transaction que l'UID de la copie) : avant, la copie n'existe pas encore sur le serveur et son UID est inconnu, donc le serveur ne pourrait pas suivre le déplacement. L'événement `DraftSent` annonce le rangement à venir dans `filing` (et non dans `moved_to`, qui ne décrit que ce qui est déjà rangé) : la barre d'état peut dire « Envoyé · rangé dans Waiting » tout de suite.
- `z` après l'envoi annule les décisions prises sur les destinataires (section 10), **pas** ce rangement : il a lieu après le jeton d'annulation de `DraftSent`. La barre d'état ne propose donc pas d'annuler le rangement, et le mail est déplacé comme n'importe quel autre depuis sa liste.
- Un envoi dont la copie dans Sent n'aboutit jamais (serveur injoignable jusqu'à la dernière tentative, compte sans dossier Sent) ne range rien : le rangement fait partie de la copie.
- Un **transfert** ne range rien, comme en v1 : la conversation transférée reste en place, et `⇧⌘↩` le dit.

## 9. Copie dans Sent

Le mail envoyé est copié dans le dossier de rôle Sent du compte qui envoie par `APPEND`, avec le flag `\Seen`, **sauf** quand le fournisseur fait lui-même cette copie, ce qui la doublerait :

| Fournisseur | Détection |
| --- | --- |
| Gmail, Google Workspace | Capacité IMAP `X-GM-EXT-1`, ou hôte SMTP `smtp.gmail.com` / `smtp.googlemail.com` |
| Fastmail | Hôte SMTP en `*.fastmail.com` ou `*.messagingengine.com` |
| Microsoft 365, Outlook.com (Exchange Online) | Hôte SMTP `smtp.office365.com` ou `smtp-mail.outlook.com` (décembre 2026) |

Exchange Online donne en outre au mail envoyé un Message-ID à lui, dans le mail que reçoivent les destinataires comme dans sa copie de Sent, et garde l'original dans `X-Microsoft-Original-Message-ID`. La synchronisation de Sent rattache donc sa copie à la ligne du mail envoyé par ce Message-ID d'origine quand le sien ne correspond pas, et la ligne prend le Message-ID du serveur (et la clé de lien qui en dérive) : c'est celui que citent les réponses (`In-Reply-To`), qui rejoignent ainsi la conversation. Avant, NiceMailer copiait aussi le mail : deux copies dans Sent, sous deux Message-ID.

Le réglage du compte `save_sent` (`auto` par défaut, `always`, `never`) force le choix si la détection se trompe (`configuration.md`).

- L'UID de la copie (`APPENDUID`, UIDPLUS) est enregistré sur la ligne `message`. Sans UIDPLUS, ou chez un fournisseur qui copie lui-même, la ligne n'a pas d'UID : la synchronisation de Sent la rattache par son `Message-ID` à son prochain passage, comme après un déplacement sans UIDPLUS (`modele de donnees.md`, section 6). La synchronisation ne doit donc pas créer une seconde ligne pour ce mail.
- Un compte sans dossier Sent : le mail est envoyé, aucune ligne n'est créée (un dossier local sans existence sur le serveur serait signalé comme disparu par la synchronisation) ; l'action se termine avec un avertissement, et la ligne `send` de l'historique en garde la trace.
- Un échec de l'`APPEND` (serveur IMAP injoignable) ne remet pas en cause l'envoi : la même action `send`, passée en phase `append`, est reprise avec les délais du spool. Après la dernière tentative, elle se termine sans copie sur le serveur.
- Tant qu'elle n'a pas d'UID, une ligne envoyée par NiceMailer depuis moins d'une heure n'est pas prise pour une orpheline par la synchronisation : la copie faite par le fournisseur peut tarder.

## 10. Écrire à quelqu'un vaut décision Inbox

À l'acceptation SMTP, chaque destinataire (À, Cc, Cci) **sans décision** reçoit la décision `inbox`, avec la source du client et une ligne `screening` dans `audit_log` de raison `sent_to` (`dossiers.md`, « Écrire à quelqu'un vaut décision Inbox »). Les mails de ces destinataires encore en Quarantine sont rangés dans l'Inbox. Les décisions existantes, y compris Banned, sont conservées. Les adresses du compte sont exclues.

Ces décisions font partie de la même commande que le rangement : `z` après l'envoi les annule avec lui.

## 11. Contrat

| Commande | Paramètres | Résultat |
| --- | --- | --- |
| `prepare_draft` | les mêmes que `create_draft` | `{draft, reused, warning}`, sans rien écrire et sans attendre une écriture en cours : le brouillon déjà commencé pour ce mail (`reused: true`), sinon la proposition, `id` 0 et `revision` 0 ; pour un transfert, ses fichiers avec un `id` négatif (copiés à la création). Mêmes refus que `create_draft` |
| `create_draft` | `kind` (`reply_all` par défaut, `reply_sender`, `forward`, `new`), `reply_to?` (id du mail répondu ou transféré, qui désigne aussi le compte, ou un autre compte s'il ne peut pas envoyer), `account?` (nouveau mail ; à défaut, ou s'il ne peut pas envoyer, le premier compte qui peut), `quote_header` (pour un transfert, le bloc de présentation) (ligne d'introduction mise en forme par le client), `body?` (le texte tapé dans une proposition, ou celui d'un brouillon abandonné à restaurer) | `{draft, reused, warning}` (`warning` : fichiers non repris d'un transfert) ; si un brouillon de réponse (ou de transfert) à ce mail existe, c'est lui (`reused: true`) ; `BODY_PENDING` si le corps du mail n'est pas encore téléchargé (il est demandé en priorité), `CANNOT_SEND` pour un compte qui ne peut pas envoyer |
| `open_draft` | `id` | `Draft` |
| `update_draft` | `id`, `revision`, et ce qui a changé : `body?`, `subject?`, `to?`, `cc?`, `bcc?` (listes entières de `{addr, name}`), `from?` (`{account_id, addr}`, une adresse de `list_senders`) | `{revision}` ; `INVALID_PARAMS` pour une adresse invalide, ou qui n'est pas celle du compte ; `CANNOT_SEND` pour un compte qui ne peut pas envoyer ; erreur `REVISION_CONFLICT` si la révision n'est pas la courante, `DRAFT_SENDING` si le brouillon est `sending` |
| `parse_addresses` | `text` | `{addresses, invalid}` : les adresses comprises, chacune une fois, et les morceaux qui n'en sont pas, tels que tapés |
| `suggest_recipients` | `query`, `limit?` (8 par défaut, 50 au plus) | `{items}` : des `{addr, name}` |
| `list_senders` | — | `{items}` : des `{account_id, account, addr, name}`, toutes les adresses des comptes qui peuvent envoyer, dans l'ordre des comptes |
| `add_draft_attachment` | `id`, `revision`, `staged` (nom du fichier dans `incoming.noindex`), `filename`, `mime_type?` | `{revision, attachment, warning}` ; `INVALID_PARAMS` pour un nom qui n'est pas un fichier déposé ou au-delà de 100 Mo |
| `remove_draft_attachment` | `id`, `revision`, `attachment_id` | `{revision}` |
| `close_draft` | `id` | — |
| `discard_draft` | `id` | `Draft` abandonné, que le client garde pour le restaurer |
| `send_draft` | `id`, `revision`, `body`, `after_send?` (`archive`, `waiting`, `todo`, `stay` ; enregistré dans le brouillon ; absent : le choix enregistré, sinon la présélection) | `{send_at}` : heure prévue de l'envoi ; `CANNOT_SEND` sans destinataire ou sans `[smtp]` |
| `cancel_send` | `id` | `Draft` remis à `editing` ; erreur `SEND_ALREADY_STARTED` |

`Draft` : `id`, `account_id` (compte du brouillon : sa conversation, son Drafts), `send_account_id` (compte qui envoie), `from` (`{addr, name}`), `to`, `cc`, `bcc` (listes de `{addr, name}`), `attachments` (`{id, filename, mime_type, size}`), `kind` (`reply`, `forward`, `new`), `forward_of`, `subject`, `body`, `revision`, `state`, `reply_to`, `after_send_target` (présélection, absente quand rien n'est rangé), `after_send` (choix de l'utilisateur, absent s'il n'y en a pas), `send_at` (si `sending`).

`quote_header` est mis en forme par le client parce que la langue et le format de date sont ceux de l'app ; le noyau ne la modifie pas. Les clients sans langue (CLI) passent une ligne anglaise.

Événements : `DraftSent {draft_id, message_id, thread_id, moved_to?, filing?, undo?}` (`filing` : le rangement d'un nouveau mail, fait après la copie dans Sent, section 8), `SendFailed {draft_id, reply_to, reason}`, `SendPartial {draft_id, refused}`.

Ces commandes sont réservées à l'app, à la TUI et au CLI : un agent (MCP) ou le serveur web reçoit `FORBIDDEN`, en attendant la confirmation des envois d'agents dans l'app (`architecture.md`, section 9).

**Envoi simulé.** Avec `NICEMAILER_FAKE_NETWORK` (scénarios `make ui-test`, essais sur une base réelle), un compte absent d'`accounts.toml` (le faux courrier de `seed`, ou un compte d'archives importé d'un mbox) répond depuis son adresse, et ses mails sont enregistrés comme acceptés à l'échéance, sans aucun réseau. Les comptes déclarés dans `accounts.toml` envoient réellement.

## 12. Réglages

| Clé | Défaut | Rôle |
| --- | --- | --- |
| `compose.undo_send_seconds` | 5 | Délai d'annulation de l'envoi, de 0 à 30 |
| `accounts.<clé>.save_sent` | `auto` | Copie dans Sent : `auto` (section 9), `always`, `never` |

## 13. Tests

- **`nm-core`** : compte qui envoie pour un compte qui ne le peut pas (celui à qui le mail a été écrit, sinon le premier), destinataires (Reply-To, réponse à son propre mail, identités retirées, doublons et casse, À vide, personne), adresse d'expédition, objet (préfixes, numéros, langues, vide), `References` (bornage, racine gardée), citation (niveaux, lignes vides, troncature), `format=flowed` (coupure, citations, espaces de fin), détection du fournisseur, présélection.
- **`nm-store`** : cycle de vie du brouillon (création, réutilisation, révision, abandon et restauration, `sending` non modifiable), réponse depuis un autre compte (file, Sent et rangement chacun dans son compte), expéditeur changé, fin d'envoi en une transaction (ligne Sent, rangement, décisions, suppression du brouillon), rejouée sans doublon.
- **`nm-engine`**, contre le Dovecot de `dev/` avec un service de soumission SMTP : envoi réel, copie dans Sent avec `APPENDUID`, rattachement par la synchronisation sans doublon, échec temporaire puis reprise, `5xx` définitif, destinataire refusé, délai d'annulation et `cancel_send`, plantage pendant le délai.
- **`nm-daemon`** : les commandes par le socket, erreurs et événements.
- **App** : tests unitaires (`InterfaceController` contre `FakeCore` : `r`, Échap, `⌘↩`, `⌘⎋`, `z` pendant le délai et après) et scénario `.uiscript` (répondre, taper, envoyer, voir la conversation rangée).

## 14. Questions ouvertes

- **Brouillons locaux dans Drafts** : faut-il, avant `append_draft`, créer une ligne `message` locale pour les lister dans Drafts ?
- **Listes de diffusion** : répondre à tous sur une liste (`List-Post`) envoie à la liste et à l'auteur ; faut-il retirer l'auteur quand il est abonné ?
- **Rangement de la réponse depuis Archive** : une relance depuis Archive devrait-elle remettre la conversation en Waiting ?
