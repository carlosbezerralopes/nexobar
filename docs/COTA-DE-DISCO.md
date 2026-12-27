# Cota de disco: ver o espaço por pessoa

Este manual é para o administrador de um servidor Linux. Ele liga a cota por usuário, para o widget [Uso por usuário](WORKERS-WIDGET.md#uso-por-usuário) mostrar o espaço de cada pessoa. Os exemplos usam a pessoa `ana`. Os comandos foram testados no Ubuntu 24.04, com ext4 na raiz e XFS num volume à parte.

**Ligar a cota não basta.** O serviço de telemetria do servidor também precisa do leitor de cota. O leitor vem numa próxima versão do serviço.

## O que aparece no widget

| No servidor | O que o widget mostra sobre o espaço |
|---|---|
| Sem cota | Nada. A velocidade do disco continua. |
| Com cota e sem limite | "Disco em uso" |
| Com cota e com limite | "Disco livre" |

"Disco livre" só aparece quando todas as pessoas com medição têm limite. Se uma delas não tiver limite, o widget mostra "Disco em uso". O tamanho médio não tem a coluna de disco.

O número conta todos os arquivos **da pessoa** naquele volume, em qualquer pasta. Arquivo de contêiner sem root fica fora.

O NexoBar não mede disco varrendo pastas. Ele usa o número da cota.

## Antes de começar

Se outro produto já administra a cota do servidor, ligue a cota pelo instalador dele. Não siga este manual.

Rode os blocos de comando na ordem, no mesmo terminal. Primeiro, confira o volume e o estado da cota:

```bash
PONTO=$(findmnt -no TARGET -T /home)
findmnt -no SOURCE,FSTYPE,OPTIONS "$PONTO"
sudo quotaon -pu "$PONTO"
```

- `PONTO` é o volume onde ficam as pastas das pessoas: `/` ou `/home`.
- `user quota on ... is on`: a cota já está ligada. Pule para o limite.
- `quotaon: command not found`: falta o pacote `quota`. Instale o pacote no preparo do seu sistema de arquivos.
- `not found or has no quota enabled`: a cota está desligada.
- Leia o texto, não o código de saída. O `quotaon -p` sai com 1 quando a cota está ligada.

O segundo comando mostra o tipo do volume. Siga a seção do ext4 ou a do XFS.

## Ligar no ext4

### Preparar

```bash
sudo apt-get update
sudo apt-get install -y quota
sudo modprobe quota_v2 || sudo apt-get install -y linux-modules-extra-$(uname -r)
sudo modprobe quota_v2
```

O kernel de nuvem (`linux-image-virtual`) não traz o módulo. Instale também o metapacote, para o próximo kernel já vir com o módulo. Sem o metapacote, a cota desliga sozinha no reinício depois de uma atualização.

```bash
dpkg -s linux-image-virtual >/dev/null 2>&1 && sudo apt-get install -y linux-image-extra-virtual
```

### Ligar

Escolha um horário sem uso. O que alguém grava durante a contagem fica fora do número.

Teste a opção antes de gravá-la no `/etc/fstab`. Uma opção errada no `fstab` deixa o volume só leitura no reinício.

```bash
sudo mount -o remount,usrjquota=aquota.user,jqfmt=vfsv1 "$PONTO"
sudo cp -p /etc/fstab /etc/fstab.antes-da-cota
```

Se o `mount` deu erro, pare aqui. Se não deu erro, abra o `/etc/fstab`. Na linha do volume, acrescente `,usrjquota=aquota.user,jqfmt=vfsv1` ao fim da quarta coluna.

```
antes:  LABEL=raiz  /  ext4  defaults  0 1
depois: LABEL=raiz  /  ext4  defaults,usrjquota=aquota.user,jqfmt=vfsv1  0 1
```

```bash
sudo systemctl daemon-reload
sudo mount -o remount "$PONTO"
sudo sync
if sudo test -e "$PONTO/aquota.user"; then sudo quotacheck -um "$PONTO"; else sudo quotacheck -cum "$PONTO"; fi
sudo quotaon -u "$PONTO"
sudo quotaon -pu "$PONTO"
```

- O número muda quando o sistema grava no disco. Um arquivo novo pode levar cerca de 30 s para entrar na conta.
- O `sync` é obrigatório. Sem ele, o arquivo recém-gravado fica fora da conta e não volta sozinho.
- A opção `-c` do `quotacheck` cria o `aquota.user` do zero e **apaga os limites**. Por isso o comando só a usa quando o arquivo não existe.

## Ligar no XFS

No XFS, a cota só liga na montagem. O `remount` não liga a cota. Em volume à parte, siga estes passos:

1. Se faltar o pacote `quota`, rode as duas primeiras linhas do bloco de preparo do ext4.
2. Pare todo uso do volume. Saia também das pastas dele no seu terminal.
3. Copie o `fstab` com `sudo cp -p /etc/fstab /etc/fstab.antes-da-cota`.
4. No `/etc/fstab`, acrescente `,uquota` à quarta coluna da linha do volume.
5. Monte o volume de novo:

```bash
sudo systemctl daemon-reload
sudo umount "$PONTO"
sudo mount "$PONTO"
sudo quotaon -pu "$PONTO"
```

Se o XFS é a raiz do sistema, a opção vai no arranque (`rootflags=uquota`). Não testamos esse caso.

## Pôr um limite (opcional)

Sem limite, o widget mostra o espaço em uso. Com limite para todas as pessoas, mostra o espaço livre. Quem chega ao limite não grava mais (`Disk quota exceeded`).

```bash
sudo setquota -u ana 50G 50G 0 0 "$PONTO"
sudo repquota -us "$PONTO"
```

Para tirar o limite, repita o `setquota` com `0` no lugar de cada `50G`.

## Conferir depois do reinício

A variável `PONTO` não sobrevive ao reinício. Rode de novo o bloco de [Antes de começar](#antes-de-começar). Depois, confira:

```bash
sudo quotaon -pu "$PONTO"
```

A cota deve voltar ligada, com os limites.

## Número errado

Esta seção vale para o ext4. Rode antes o bloco de [Antes de começar](#antes-de-começar). Depois, conte de novo, num horário sem uso:

```bash
sudo quotaoff -u "$PONTO"
sudo sync
sudo quotacheck -um "$PONTO"
sudo quotaon -u "$PONTO"
```

## Desligar

Rode antes o bloco de [Antes de começar](#antes-de-começar). O comando abaixo restaura o `fstab` inteiro a partir da cópia. Se o `fstab` mudou depois da cópia, não restaure: apague só a opção de cota.

```bash
sudo quotaoff -u "$PONTO"
sudo cp -p /etc/fstab.antes-da-cota /etc/fstab
sudo systemctl daemon-reload
```

A opção sai da montagem no próximo reinício. No ext4, o `aquota.user` fica no volume, com os limites.
