# Run at the repository root after audit.mjs. Inventory the controlled fixtures only.
$ErrorActionPreference = 'Stop'
$defs = (Get-Content -Encoding utf8 -Raw crates/fakt-views/en16931-bt-paths.json | ConvertFrom-Json).terms
$paths = @{}
foreach ($entry in $defs.PSObject.Properties) {
    $paths[[int]$entry.Name.Substring(3)] = @($entry.Value.ubl.Replace('/Invoice/', '/i:Invoice/'), $entry.Value.cii)
}
# Terms represented by qualifiers, multiple branches or context-specific paths.
$paths[17] = '//cac:OriginatorDocumentReference/cbc:ID',"//ram:AdditionalReferencedDocument[ram:TypeCode='50']/ram:IssuerAssignedID"
$paths[18] = "//cac:AdditionalDocumentReference[cbc:DocumentTypeCode='130']/cbc:ID","//ram:ApplicableHeaderTradeAgreement/ram:AdditionalReferencedDocument[ram:TypeCode='130']/ram:IssuerAssignedID"
$paths[21] = "//cbc:Note[starts-with(.,'#AAI#')]","//ram:IncludedNote/ram:SubjectCode"
$paths[32] = "//cac:PartyTaxScheme[cac:TaxScheme/cbc:ID='FC']/cbc:CompanyID","//ram:SpecifiedTaxRegistration/ram:ID[@schemeID='FC']"
$paths[82] = '//cbc:PaymentMeansCode/@name','//ram:SpecifiedTradeSettlementPaymentMeans/ram:Information'
$paths[90] = "//cac:PartyIdentification/cbc:ID[@schemeID='SEPA']",'//ram:CreditorReferenceID'
$paths[111] = "//cac:TaxTotal/cbc:TaxAmount[@currencyID='SEK']","//ram:TaxTotalAmount[@currencyID='SEK']"
$paths[122] = "//cac:AdditionalDocumentReference[cbc:DocumentDescription]/cbc:ID","//ram:AdditionalReferencedDocument[ram:TypeCode='916']/ram:IssuerAssignedID"
$paths[123] = '//cac:AdditionalDocumentReference/cbc:DocumentDescription','//ram:AdditionalReferencedDocument/ram:Name'
$paths[124] = '//cac:Attachment/cac:ExternalReference/cbc:URI','//ram:AdditionalReferencedDocument/ram:URIID'
$paths[125] = '//cbc:EmbeddedDocumentBinaryObject','//ram:AttachmentBinaryObject'
$paths[128] = '//cac:InvoiceLine/cac:DocumentReference/cbc:ID','//ram:SpecifiedLineTradeSettlement/ram:AdditionalReferencedDocument/ram:IssuerAssignedID'
$paths[130] = '//cbc:InvoicedQuantity/@unitCode','//ram:BilledQuantity/@unitCode'
$paths[147] = '//cac:Price/cac:AllowanceCharge/cbc:Amount','//ram:GrossPriceProductTradePrice/ram:AppliedTradeAllowanceCharge/ram:ActualAmount'
$paths[150] = '//cbc:BaseQuantity/@unitCode','//ram:BasisQuantity/@unitCode'
foreach ($start in 92,99,136,141) {
    $charge = if ($start -in 99,141) {'true'} else {'false'}
    $baseU = if ($start -lt 136) {'/i:Invoice'} else {'//cac:InvoiceLine'}
    $baseC = if ($start -lt 136) {'//ram:ApplicableHeaderTradeSettlement'} else {'//ram:SpecifiedLineTradeSettlement'}
    $u = 'cbc:Amount','cbc:BaseAmount','cbc:MultiplierFactorNumeric'
    $c = 'ram:ActualAmount','ram:BasisAmount','ram:CalculationPercent'
    if ($start -lt 136) {
        $u += 'cac:TaxCategory/cbc:ID','cac:TaxCategory/cbc:Percent'
        $c += 'ram:CategoryTradeTax/ram:CategoryCode','ram:CategoryTradeTax/ram:RateApplicablePercent'
    }
    $u += 'cbc:AllowanceChargeReason','cbc:AllowanceChargeReasonCode'
    $c += 'ram:Reason','ram:ReasonCode'
    for ($i=0; $i -lt $u.Count; $i++) {
        $paths[$start+$i] = "$baseU/cac:AllowanceCharge[cbc:ChargeIndicator='$charge']/$($u[$i])","$baseC/ram:SpecifiedTradeAllowanceCharge[ram:ChargeIndicator/udt:Indicator='$charge']/$($c[$i])"
    }
}
foreach ($id in 29,46,60,71) {
    $paths[$id][1] = $paths[$id][1].Replace('/ram:ID','/ram:GlobalID')
}
$paths[149][1] = '//ram:GrossPriceProductTradePrice/ram:BasisQuantity'
$rows = @{}
foreach ($folder in 'business','reverse') {
    $side = [int]($folder -eq 'reverse')
    foreach ($file in 'full','transfer','debit','vatdate') {
        $xml = [xml](Get-Content -Encoding utf8 -Raw "target/feature/$folder/$file.xml")
        $ns = [Xml.XmlNamespaceManager]::new($xml.NameTable)
        foreach ($prefix in 'i','cbc','cac','rsm','ram','udt','qdt') {
            $key = if ($prefix -eq 'i') {''} else {$prefix}
            $ns.AddNamespace($prefix,$xml.DocumentElement.GetNamespaceOfPrefix($key))
        }
        foreach ($id in $paths.Keys) {
            $node = $xml.CreateNavigator().Evaluate("string($($paths[$id][$side]))",$ns)
            if ($node -and $node.Trim() -and !$rows["$side-$id"]) {
                $rows["$side-$id"] = "$file/$node"
            }
        }
    }
}
$lines = foreach ($id in ($paths.Keys | Sort-Object)) {
    "BT-$id|$($rows["0-$id"])|$($rows["1-$id"])".Replace('|',[char]9)
}
[IO.File]::WriteAllLines("$PWD/target/feature/terms.tsv",[string[]]$lines,[Text.UTF8Encoding]::new($false))
if ($lines.Count -ne 164 -or ($lines | Where-Object {$_ -match "\t\t|\t$"})) {
    throw 'Missing business terms. Inspect target/feature/terms.tsv'
}
