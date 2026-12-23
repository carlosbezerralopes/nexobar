# IA — sessão existente e paridade

O projeto prioriza **não acessar credenciais, não iniciar login e não procurar outra autenticação se a consulta falhar**, mesmo quando isso limita a paridade com a referência. O contrato atual está em [SESSION-ONLY.md](SESSION-ONLY.md).

| Provedor | Fonte atual | Diferença intencional do fork |
|---|---|---|
| Claude Mac/Windows0.3.1 | /usage nativo em PTY/ConPTY temporário, pasta configurada já confiável | Sem cache Desktop, Keychain, endpoint próprio ou inferência. Nunca /usage via -p. Pedido de confiança/login aborta. Windows requer claude.exe nativo; consulta física pendente. |
| Codex | CLI `account/rateLimits/read` | Sem leitura direta de auth.json ou fallback de snapshot em falhas. O plano usa os nomes do Codex: `prolite` = Pro 100, `pro` = Pro 200, `promax` = Pro 500. |
| Kiro | Mac e Windows: ACP v3 `_kiro/account/getUsage`, fallback para `/usage` v2 não interativo. No Windows, o ACP ainda não teve validação nativa | Sem token SQLite, chamada própria a GetUsageLimits ou recuperação por outra credencial. O ACP nunca abre sessão nem envia prompt. Autenticação, limite de consultas e timeout não acionam o fallback. |
| Copilot | `gh api` pela sessão da CLI | Sem exportar token nem ler hosts.yml. |
| Antigravity | CLI `agy --print /usage` não interativa (Mac e Windows, 0.7.2); no Mac, a conta pelo `agy login --status` | Sem bridge do IDE/captura de CSRF ou outra identidade. O `--status` só roda depois de uma leitura boa, com timeout de 10 s, e só o e-mail mascarado é guardado (1 h). O `agy` 1.6.2 não informa o plano. Outro comando em `--print` vira prompt e gasta cota: não use. |
| Cursor, Grok, OpenCode Go, GLM | Indisponíveis neste modo | Leitores e parsers removidos do código. Os indicadores ficam na lista, desligados, sem fonte. Não se presume que estejam deslogados. |

Contas extras do Claude (Rust): o C# só aceita a pasta candidata com `.credentials.json`; o Rust aceita qualquer pasta cujo `.claude.json` traga a identidade, porque a política acima proíbe tocar em credenciais. Uma pasta deslogada entra na lista e a consulta dela falha como indisponível. Registradas e descobertas somam no máximo 8, como no C#.

Conta do Antigravity (Rust): a fonte é `agy login --status`, rodado só depois de uma leitura boa do `/usage`, com prazo de 10 s. Só o e-mail mascarado vai ao campo `conta` do `ia.json`. A conta fica em memória por 1 h (5 min sem conta). Falha, prazo, saída 1 ou formato novo mantêm só a cota. `chave` e plano ficam nulos. Outro comando em `agy --print` vira prompt e gasta cota: não use.

Sessões por conta (Rust, campo `sessoes` do `ia.json`): o serviço conta processos e arquivos de sessão que o cliente já grava, na cadência da atividade. Não consulta o modelo, não abre processo, não lê credencial e não leva caminho, título nem prompt ao arquivo. O Claude usa os arquivos `sessions/<pid>.json`; o Codex, o `app-server` e os `rollout-*.jsonl`; o Kiro e o Antigravity, os processos. Quando a fonte não sabe contar, o campo fica ausente, nunca 0. As regras de cada cliente estão na seção 6 de [SERVICO-TELEMETRIA.md](SERVICO-TELEMETRIA.md). O Copilot não informa o campo.

Título com sufixo de promoção (Claude, Rust e Windows): desde o Claude Code 2.1.357, medido numa tela do Windows, o título da semana geral vem como `Current week (all models) · Up to 2x`. O sufixo é descartado, e o título sem sufixo segue igual; a sessão aceita o mesmo sufixo. O Swift ainda não aceita o sufixo. No Rust, seção geral semanal sem percentual, ou título de geral que não casa com o aceito, dá erro `malformado` em vez de sumir calado do cartão. Com erro, o motor mantém as janelas da última leitura boa, sem as que já venceram.

Os parsers puros preservam percentuais utilizados, janelas, renovação e quantidades explicitamente informadas. Não se transforma percentual arredondado em créditos/tokens. Falha não restaura a cota anterior; o arquivo de estado guarda apenas contagem de falhas e pausa de consultas.

## Janelas realmente disponíveis

A barra apresenta somente as janelas de conta informadas pelo cliente. Janelas por modelo não assumem o lugar de sessão/semanal. O `mac.json` as publica à parte (`escopo: "modelo"`) e o widget dos workers as mostra numa linha própria abaixo da cota da conta, só com altura; a barra de menus não muda. Uma janela semanal única ocupa uma única linha, mesmo com preferência de duas linhas. Se o plano passar a informar uma sessão e uma semanal, ambas reaparecem no layout escolhido. Não é uma regra fixa sobre assinatura ou duração: a decisão acompanha cada resposta.

Se nenhum dado for obtido, aparece apenas indisponibilidade, sem duas linhas artificiais. Tempo restante usa o reset informado e não confirma renovação sozinho. Cliques continuam abrindo apenas os detalhes do provedor escolhido.

## Recursos mantidos e limites

Atividade passiva, privacidade dos detalhes e observação de renovação continuam usando dados locais/leituras válidas, sem login. Copilot/OpenCode/GLM não ganham estado de trabalho presumido quando a fonte não publica esse dado. O comportamento não afirma observar todas as contas e sessões.

Histórico de consumo e orçamento por dias úteis continuam sem coleta ativada. A cadência de consulta e perfis múltiplos não reproduzem integralmente o fork. Essas diferenças estão subordinadas à política de não acessar credenciais solicitada pelo usuário, e não serão contornadas para manter números na barra.

Referência de parsers/comportamento: carlosbezerralopes/codenotch, revisão `1a33306a1fbd32d0dc185c1ca2507072365bd417`. Atribuições permanecem em THIRD_PARTY_NOTICES.md. A validação atual distingue testes de fixtures de consultas live a contas.
