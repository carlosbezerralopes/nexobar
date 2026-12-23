#Requires -Version 7
# Confere o extract.actionsdata da extensão, com um intent por widget configurável: WorkersWidgetIntent (machineIDs, array de String)
# e UsersWidgetIntent (machineID, String). Nenhum parâmetro pode ser entidade.
# O app tem assinatura ad-hoc (sem Team ID) e o linkd não reidrata AppEntity na extensão (`is not a registered AppEntity
# identifier`), o que esvaziava a escolha do widget. Sai com erro se o metadado voltar a declarar entidade.
param([Parameter(Mandatory)][string]$ActionsData)
$ErrorActionPreference = 'Stop'
$stringTypeIdentifier = 0   # medido: [String] gera 0 e [Int] gera 2 no appintentsmetadataprocessor do Xcode 27.3
$data = Get-Content -Raw $ActionsData | ConvertFrom-Json -AsHashtable -Depth 50
$problems = [System.Collections.Generic.List[string]]::new()
# nome da ação -> (parâmetro, array?)
$expected = [ordered]@{ WorkersWidgetIntent = @{ Parameter = 'machineIDs'; Array = $true }; UsersWidgetIntent = @{ Parameter = 'machineID'; Array = $false } }
foreach ($name in $expected.Keys) {
    $action = $data.actions[$name]
    if (-not $action) { $problems.Add("ação $name ausente"); continue }
    $parameterName = $expected[$name].Parameter
    $parameter = @($action.parameters | Where-Object { $_.name -eq $parameterName })[0]
    if (-not $parameter) { $problems.Add("parâmetro $parameterName de $name ausente") } else {
        $member = if ($expected[$name].Array) { $parameter.valueType.array.wrapper.memberValueType } else { $parameter.valueType }
        if (-not $member -or -not $member.ContainsKey('primitive')) {
            $problems.Add("$name.$parameterName não é primitivo: $($parameter.valueType | ConvertTo-Json -Compress -Depth 20)")
        } elseif ($member.primitive.wrapper.typeIdentifier -ne $stringTypeIdentifier) {
            $problems.Add("$name.$parameterName não é String (typeIdentifier $($member.primitive.wrapper.typeIdentifier))")
        }
    }
    foreach ($each in $action.parameters) {
        if (($each.valueType | ConvertTo-Json -Compress -Depth 20) -match '"entity"') { $problems.Add("o parâmetro $($each.name) de $name usa entidade") }
    }
}
if ($data.entities.Count -gt 0) { $problems.Add("entidades declaradas: $($data.entities.Keys -join ', ')") }
if ($problems.Count -gt 0) { throw "Metadado do widget inválido: $($problems -join '; ')" }
Write-Output 'Metadado do widget ok: WorkersWidgetIntent.machineIDs é array de String, UsersWidgetIntent.machineID é String, sem entidades.'
