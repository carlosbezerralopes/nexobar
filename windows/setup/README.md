# Instalador Windows — 0.7.3

`NexoBar-Setup-x64.exe` é um aplicativo WPF para Windows 11 x64, autocontido e de arquivo único. Não exige PowerShell, .NET SDK, Visual Studio ou SignTool na máquina de destino. Executa como usuário; somente a importação opcional e consentida do certificado público usa um helper elevado do próprio EXE.

O usuário escolhe faixa, bandeja e WidBar independentemente (o WidBar e o companion vêm marcados em instalação nova; uma preferência `WidgetEnabled: false` é respeitada), revisa o destino e confirma a instalação. A inicialização automática é uma escolha separada: vem marcada em instalação nova; em atualização, segue o atalho Startup existente e, se ligada, é reapontada para a nova versão. O app também a liga ou desliga em **Iniciar com o Windows**. Em instalação nova, somente CPU/memória começam habilitadas; todos os indicadores de IA ficam desligados.

O aplicativo fica em `%LOCALAPPDATA%/Programs/NexoBar/versions/<versão>`. O recibo `install-state.json` e o atalho próprio no menu Iniciar identificam a instalação. A instalação sobrescreve: depois de confirmar a nova versão, as pastas de versões anteriores são removidas, e uma pasta existente da mesma versão que não seja idêntica ao pacote é substituída (movida de lado e restaurada se a instalação falhar). Uma versão superior não é substituída; um recibo de outro produto é recusado. Arquivos presos brevemente por antivírus/Explorer são tentados de novo por cerca de 5 s. Se o NexoBar estiver em execução na sessão, o instalador o fecha antes da troca de versão e o reabre ao final. Ele reconhece o NexoBar pelo recurso de versão do executável (`OriginalFilename` `NexoBar.dll`, produto `NexoBar`), não só pelo nome do processo: outro programa chamado `nexobar.exe` não bloqueia a instalação nem é fechado.

As preferências em `%LOCALAPPDATA%/NexoBar/indicators.json` recebem somente os três booleanos de apresentação confirmados. Campos desconhecidos, ordem, nomes, pastas das CLIs, largura, posições, visibilidade de renovação e espaço entre linhas são preservados. JSON corrompido ou schema desconhecido permanece intacto e gera pendência; alteração concorrente exige nova revisão. Nenhuma CLI de IA, autenticação ou coletor é instanciado pelo instalador.

**Protocolo `nexobar:`.** O instalador grava em `HKCU\Software\Classes\nexobar` o protocolo que aponta para o `NexoBar.exe` instalado, e preserva a chave quando ela pertence a outro aplicativo. O app instalado corrige o caminho ao subir, se a chave aponta para outra versão do NexoBar. Limite: a operação que remove a chave existe, mas o instalador ainda não tem fluxo de desinstalação que a chame. É a primeira chave de registro do NexoBar. O portátil não grava registro. Veja [linha de comando e protocolo](../README.md#linha-de-comando-e-protocolo).

WidBar é um produto separado, identificado pela [página oficial na Microsoft Store](https://apps.microsoft.com/detail/9PKLDNM83TP9). O instalador apresenta a página/termos antes da confirmação. Reutiliza o host compatível; se necessário, usa `winget` já existente com ID exato, fonte `msstore` e `--no-upgrade`. Sem winget, abre a Store e permite retomar. Um companion ausente ou mais antigo que o do pacote é trabalho pendente: toda nova execução do instalador o retoma, mesmo com o aplicativo já instalado nesta versão (a revisão mostra "Companion WidBar ausente ou desatualizado"). Resultado de processo não prova instalação: o pacote é consultado novamente. O instalador não inicia login nem aceita termos automaticamente.

O companion é instalado pelo `PackageManager.AddPackageAsync` com `ForceTargetApplicationShutdown` e `ForceApplicationShutdown`, que fecham o companion em uso. Se o WidBar ainda prender o pacote, o instalador fecha somente os processos do WidBar oficial e do companion, repete a atualização uma vez e reabre o WidBar. A instalação do aplicativo permanece válida se Store, confiança ou companion ficarem pendentes. Ao concluir, abra WidBar e adicione/arraste **NexoBar** pelo catálogo. Não há posicionamento automático: configurações privadas do host não são alteradas.

## Integridade e confiança

O manifesto e o ZIP são recursos internos do EXE, cobertos pela assinatura final do executável. Cada arquivo é conferido por tamanho/SHA256; caminhos absolutos, traversal, ADS, links, reparse points e duplicatas sem distinção de caixa são recusados. A assinatura CMS do MSIX é verificada e `WinVerifyTrust` com `WTD_HASH_ONLY_FLAG` comprova o digest via SIP separadamente da verificação normal de confiança. Uma falha de cadeia nunca é aceita como prova de integridade.

O certificado `CN=NexoBar` é autoassinado, de assinatura de código e vale 10 anos (versionado em `windows/setup/publisher.cer`, somente a parte pública; a chave privada fica no cofre do mantenedor). O MSIX leva carimbo de tempo RFC 3161, então a assinatura continua válida depois que o certificado vence. Se o certificado não for confiável, a tela de revisão mostra subject, validade e SHA256 do certificado, e **Instalar** é a autorização: não há segunda caixa de diálogo, só o UAC. A autorização permite importar **somente o certificado público DER incorporado** em `LocalMachine/TrustedPeople`, após UAC. O helper revalida payload, identidade, assinatura e certificado; não recebe caminhos, certificados ou destinos arbitrários. Não importa PFX/chaves, não copia o aplicativo e não altera preferências/Store sob outra identidade. Cancelamento mantém o companion pendente. A política local pode impedir a instalação; o instalador não muda essa política.

APIs documentadas: [WINTRUST_DATA](https://learn.microsoft.com/windows/win32/api/wintrust/ns-wintrust-wintrust_data), [AddPackageAsync](https://learn.microsoft.com/uwp/api/windows.management.deployment.packagemanager.addpackageasync). As verificações criptográficas usam somente o cache local de revogação, sem prometer verificação online de revogação.

## Compilar

Desenvolvimento exige Windows x64, PowerShell 7, SDK .NET 10 e acesso ao NuGet. Gere primeiro o portátil 0.7.3 e o companion MSIX 0.7.3.x assinado com `windows/widbar/sign.ps1` (certificado e carimbo de tempo; veja o [README do companion](../widbar/README.md#assinar)). A identidade exigida é `NexoBar.Widget`, publisher `CN=NexoBar`, arquitetura x64.

```powershell
pwsh -NoProfile -File windows/setup/build.ps1 `
  -PortableDirectory C:/build/portable/publish `
  -SignedCompanion C:/build/NexoBar-WidBar-x64-0.7.3-signed.msix `
  -PawnIODirectory C:/build/pawnio `
  -ArtifactsDirectory C:/build/setup
```

`-PublicCertificate` assume `windows/setup/publisher.cer`. Deve ser público DER e coincidir com o signatário. O build recusa MSIX sem carimbo de tempo. `-PawnIODirectory` precisa de `PawnIO_setup.exe` 2.2.0 (SHA256 `1f519a22…3032`), `COPYING.txt` e `README-PawnIO.txt`. O build recusa MSIX não assinado/confiável no ambiente de build e material privado; inclui app/runtime, documentação e licenças, excluindo harnesses, fonte, PDBs, caches, relatórios e scripts de diagnóstico. Gera `publish/NexoBar-Setup-x64.exe`, `build-result.json` e a verificação do recurso incorporado. A assinatura do EXE é etapa de distribuição separada, obrigatória antes da entrega final: `windows/widbar/sign.ps1 -Package <publish>/NexoBar-Setup-x64.exe -Output <assinado>.exe`, com o mesmo certificado e carimbo de tempo do companion. Depois de assinar, confira o EXE assinado com `--verify-embedded-payload`. O script não instala nem publica nada.

Um build de desenvolvimento sem `SetupPayloadDirectory` compila e mostra erro claro de recurso ausente; não instala arquivos fictícios. Os modos `--verify-embedded-payload` e `--verify-package <arquivo.msix>` são somente leitura e retornam JSON/exit code quando a saída é redirecionada.

```powershell
dotnet run --project windows/setup/tests/NexoBar.Setup.Tests.csproj -c Release `
  --artifacts-path C:/build/setup-tests -- C:/build/setup-fixtures
```

A versão 0.7.3 atualiza a 0.7.2, a 0.7.1 e a 0.7.0, e recusa downgrade. A instalação física é uma verificação separada das fixtures.

O harness utiliza diretórios exclusivos e serviços injetáveis. Store, MSIX, certificados e atalhos Windows são simulados; a transação e as gravações em arquivos são reais somente dentro do diretório de fixtures. Cobre hash/ZIP, versões, reuso, rollback, cancelamento, pendências, concorrência de preferências e ausência de escrita no Startup. Build e testes não comprovam instalação física, UAC, Store, aparência WPF ou descoberta no WidBar; essas verificações exigem execução nativa separada e autorização explícita. A gravação real da chave `nexobar:` e a abertura pelo shell também ficam para a verificação física.
