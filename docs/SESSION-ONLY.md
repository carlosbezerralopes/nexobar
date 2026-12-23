# Consultas pela sessão existente

Sem leitura direta de Keychain/tokens, login, navegador de autenticação ou inferência para obter cotas. Cada CLI continua responsável por sua sessão. Fonte ausente/falha retorna indisponível, sem outra credencial ou números antigos.

| Provedor | macOS | Windows |
|---|---|---|
| Claude | /usage nativo em PTY temporário, macOS0.3.1 | /usage nativo em ConPTY temporário, Windows0.3.1; teste físico pendente |
| Codex | codex app-server → account/rateLimits/read | Mesmo protocolo pela CLI existente. Plano `prolite` = Pro 100, `pro` = Pro 200, `promax` = Pro 500. |
| Kiro | kiro-cli acp --agent-engine v3 → _kiro/account/getUsage, sem sessão nem prompt; se indisponível ou sem cotas, kiro-cli chat --agent-engine v2 --no-interactive /usage | Mesma sequência e mesmo fallback pela CLI existente; ACP sem validação nativa no Windows |
| Copilot | gh api --hostname github.com copilot_internal/user | Mesmo comando pela sessão gh |
| Antigravity | agy --print /usage; conta (Mac): agy login --status | Indisponível até validar interface segura nesta plataforma. A conta sai só depois de uma leitura boa, pelo mesmo caminho seguro (ambiente não interativo, saída limitada, 10 s); falha dá conta ausente e a cota continua. |
| Cursor, Grok, OpenCode Go, GLM | Indisponíveis neste modo | Indisponíveis neste modo |

## Claude Code

O Mac0.3.1 usa [consulta temporária nativa /usage](CLAUDE-USAGE-MAC.md), com pasta escolhida em Personalizar…. O terminal auxiliar é invisível, tem timeout45s, saída limitada e grupo próprio encerrado. Safe mode desabilita customizações; ferramentas ficam vazias. Nunca aceita trust/setup/login nem usa /usage em modo -p. O próprio cliente usa sua sessão interna; o app não extrai autenticação. Cadência5min ou manual, sem fallback para statusline/cache quando falha.

A verificação com CLI2.1.309 mostrou que a flag composta de tráfego podia impedir o /usage. Sem essa flag, em uma pasta já confiável, o cliente entregou as janelas de cotas e o binárioNexoBar confirmou zero processos próprios após fechar. Não generalizar esse comportamento para todas as versões ou sessões; dados da conta não são publicados.

O Windows0.3.1 usa `claude.exe` nativo em ConPTY, com pasta obrigatória escolhida em Personalizar…, timeout45s e Job de processos próprio. Não executa shim `.cmd` do Claude, não aceita confiança/login e não usa a ponte como fallback. Cadência5min ou manual. Codex tem pasta opcional. Nenhum settings do Claude é alterado pela atualização. Execução física do transporte Windows ainda precisa ser validada.

## Processos e verificações

Consultas externas têm entrada/protocolo delimitados, saída limitada, timeout e encerramento de processos próprios. O ambiente desabilita prompts/navegador onde o cliente permite. A aplicação não implementa renovação de autenticação. Falhas não restauram cotas anteriores.

Testes Swift de sessão/ponte, testes Python do produtor/instalador e fixtures do núcleo Windows validam partes do contrato sem contas reais. `--diagnose-claude` aciona uma consulta real pela sessão existente e retorna diagnóstico sanitizado; não é uma inspeção passiva de cache. O harness sintético Windows é separado e não chama Claude. Leitores/parser de cache legado permanecem para regressões históricas, sem serem chamados pelo runtime Claude.
