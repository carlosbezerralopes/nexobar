#Requires -Version 7
# Confere o extract.actionsdata da extensão, com um intent por widget configurável e o do botão de página: WorkersWidgetIntent
# (machineIDs, array de String), UsersWidgetIntent (machineID, String) e UsersPageIntent (machineID e size String, page Int, order
# array de String). Nenhum parâmetro pode ser entidade.
# O app tem assinatura ad-hoc (sem Team ID) e o linkd não reidrata AppEntity na extensão (`is not a registered AppEntity
# identifier`), o que esvaziava a escolha do widget. Sai com erro se o metadado voltar a declarar entidade.
param([Parameter(Mandatory)][string]$ActionsData)
$ErrorActionPreference = 'Stop'
$typeIdentifiers = @{ String = 0; Int = 2 }   # medido no appintentsmetadataprocessor do Xcode 27.3: [String] gera 0 e Int simples, 2
$data = Get-Content -Raw $ActionsData | ConvertFrom-Json -AsHashtable -Depth 50
$problems = [System.Collections.Generic.List[string]]::new()
# nome da ação -> parâmetros (nome, tipo, array?)
$expected = [ordered]@{
    WorkersWidgetIntent = @(@{ Parameter = 'machineIDs'; Type = 'String'; Array = $true })
    UsersWidgetIntent   = @(@{ Parameter = 'machineID'; Type = 'String'; Array = $false })
    UsersPageIntent     = @(
        @{ Parameter = 'machineID'; Type = 'String'; Array = $false }, @{ Parameter = 'size'; Type = 'String'; Array = $false },
        @{ Parameter = 'page'; Type = 'Int'; Array = $false }, @{ Parameter = 'order'; Type = 'String'; Array = $true })
}
foreach ($name in $expected.Keys) {
    $action = $data.actions[$name]
    if (-not $action) { $problems.Add("ação $name ausente"); continue }
    foreach ($want in $expected[$name]) {
        $parameter = @($action.parameters | Where-Object { $_.name -eq $want.Parameter })[0]
        if (-not $parameter) { $problems.Add("parâmetro $($want.Parameter) de $name ausente"); continue }
        $member = if ($want.Array) { $parameter.valueType.array.wrapper.memberValueType } else { $parameter.valueType }
        if (-not $member -or -not $member.ContainsKey('primitive')) {
            $problems.Add("$name.$($want.Parameter) não é primitivo: $($parameter.valueType | ConvertTo-Json -Compress -Depth 20)")
        } elseif ($member.primitive.wrapper.typeIdentifier -ne $typeIdentifiers[$want.Type]) {
            $problems.Add("$name.$($want.Parameter) não é $($want.Type) (typeIdentifier $($member.primitive.wrapper.typeIdentifier))")
        }
    }
    foreach ($each in $action.parameters) {
        if (($each.valueType | ConvertTo-Json -Compress -Depth 20) -match '"entity"') { $problems.Add("o parâmetro $($each.name) de $name usa entidade") }
    }
}
if ($data.entities.Count -gt 0) { $problems.Add("entidades declaradas: $($data.entities.Keys -join ', ')") }
if ($problems.Count -gt 0) { throw "Metadado do widget inválido: $($problems -join '; ')" }
Write-Output 'Metadado do widget ok: WorkersWidgetIntent.machineIDs é array de String, UsersWidgetIntent.machineID é String, UsersPageIntent (machineID, size, page, order) com tipos primitivos, sem entidades.'
