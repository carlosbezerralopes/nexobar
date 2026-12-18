#Requires -Version 7
# Confere o extract.actionsdata do widget: o parâmetro das máquinas tem de ser um array de String, nunca de entidade.
# O app tem assinatura ad-hoc (sem Team ID) e o linkd não reidrata AppEntity na extensão (`is not a registered AppEntity
# identifier`), o que esvaziava a escolha do widget. Sai com erro se o metadado voltar a declarar entidade.
param([Parameter(Mandatory)][string]$ActionsData)
$ErrorActionPreference = 'Stop'
$stringTypeIdentifier = 0   # medido: [String] gera 0 e [Int] gera 2 no appintentsmetadataprocessor do Xcode 27.3
$data = Get-Content -Raw $ActionsData | ConvertFrom-Json -AsHashtable -Depth 50
$problems = [System.Collections.Generic.List[string]]::new()
$action = $data.actions['WorkersWidgetIntent']
if (-not $action) { $problems.Add('ação WorkersWidgetIntent ausente') } else {
    $parameter = @($action.parameters | Where-Object { $_.name -eq 'machineIDs' })[0]
    if (-not $parameter) { $problems.Add('parâmetro machineIDs ausente') } else {
        $member = $parameter.valueType.array.wrapper.memberValueType
        if (-not $member -or -not $member.ContainsKey('primitive')) {
            $problems.Add("machineIDs não é array de primitivo: $($parameter.valueType | ConvertTo-Json -Compress -Depth 20)")
        } elseif ($member.primitive.wrapper.typeIdentifier -ne $stringTypeIdentifier) {
            $problems.Add("machineIDs não é array de String (typeIdentifier $($member.primitive.wrapper.typeIdentifier))")
        }
    }
    foreach ($each in $action.parameters) {
        if (($each.valueType | ConvertTo-Json -Compress -Depth 20) -match '"entity"') { $problems.Add("o parâmetro $($each.name) usa entidade") }
    }
}
if ($data.entities.Count -gt 0) { $problems.Add("entidades declaradas: $($data.entities.Keys -join ', ')") }
if ($problems.Count -gt 0) { throw "Metadado do widget inválido: $($problems -join '; ')" }
Write-Output 'Metadado do widget ok: machineIDs é array de String, sem entidades.'
