# Collect actual active native runtime license texts. No network fetches and no
# change to Cargo.lock: this script must be called after the lock was frozen.
param(
    [Parameter(Mandatory)][string]$MetadataFile,
    [Parameter(Mandatory)][string]$RepositoryRoot,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$Target='x86_64-pc-windows-msvc'
)
$ErrorActionPreference='Stop'
$repo=(Resolve-Path -LiteralPath $RepositoryRoot).Path
$meta=Get-Content -LiteralPath $MetadataFile -Raw | ConvertFrom-Json -AsHashtable
if(!$meta.resolve.root){throw 'Cargo metadata has no root package; run in the standalone prototype workspace'}
if((Test-Path -LiteralPath $OutputDirectory) -and @(Get-ChildItem -LiteralPath $OutputDirectory -Force).Count){throw 'License output must be a new or empty directory'}
$out=(New-Item -ItemType Directory -Force -Path $OutputDirectory).FullName
$issues=[System.Collections.Generic.List[string]]::new()
$records=[System.Collections.Generic.List[object]]::new()
$packages=@{}; foreach($p in $meta.packages){$packages[$p.id]=$p}
$nodes=@{}; foreach($n in $meta.resolve.nodes){$nodes[$n.id]=$n}
$rootId=[string]$meta.resolve.root
$todo=[System.Collections.Generic.Queue[string]]::new()
$seen=[System.Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
$todo.Enqueue($rootId)
# Cargo metadata must have been generated with --locked --filter-platform TARGET.
# Traverse resolved, active normal dependency edges; build/dev-only crates never
# get silently counted as runtime. Compare closure against cargo tree independently.
while($todo.Count){
    $id=$todo.Dequeue()
    if(!$seen.Add($id)){continue}
    if(!$nodes.ContainsKey($id) -or !$packages.ContainsKey($id)){throw "Metadata missing resolved package $id"}
    foreach($dep in $nodes[$id].deps){
        if(@($dep.dep_kinds | Where-Object {$null -eq $_.kind -or $_.kind -eq 'normal'}).Count){$todo.Enqueue([string]$dep.pkg)}
    }
}
$tree=@(& cargo tree --locked --target $Target -e normal --prefix none --format '{p}')
if($LASTEXITCODE){throw 'Locked runtime cargo tree failed'}
$treePairs=[System.Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
foreach($line in $tree){
    $value=([string]$line).Trim(); if(!$value){continue}
    if($value -notmatch '^([A-Za-z0-9_-]+) v([^\s]+)(?:\s+.*)?$'){throw "Unrecognized cargo tree package line: $value"}
    [void]$treePairs.Add("$($Matches[1])@$($Matches[2])")
}
# cargo metadata's resolver can contain a feature union from other build/dev
# contexts even with --filter-platform (observed in actual Stage 3 metadata).
# The locked target cargo tree -e normal is the active graph authority. Cross
# check its exact name/version against resolved metadata IDs and require an
# unambiguous ID, while recording (not licensing as active) union-only nodes.
$metadataClosureCount=$seen.Count
$byPair=@{}
foreach($id in $seen){
    $p=$packages[$id];$pair="$($p.name)@$($p.version)"
    if(!$byPair.ContainsKey($pair)){$byPair[$pair]=[System.Collections.Generic.List[string]]::new()}
    $byPair[$pair].Add($id)
}
$activeIds=[System.Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
foreach($pair in $treePairs){
    if(!$byPair.ContainsKey($pair)){$issues.Add("Active native cargo tree package absent from filtered metadata normal closure: $pair");continue}
    if($byPair[$pair].Count -ne 1){$issues.Add("Ambiguous exact package ID for active native cargo tree package: $pair");continue}
    [void]$activeIds.Add($byPair[$pair][0])
}
if(!$activeIds.Contains($rootId)){$issues.Add('Actual normal cargo tree omits prototype root package')}
$seen=$activeIds
# This is a conservative gate for known SPDX choices, NOT a substitute for legal
# review. Parse OR / AND / parentheses rather than assuming that any mention of
# MIT means an entire mixed-copyleft expression is license-compatible.
$allowedAtoms=@('MIT','Apache-2.0','BSD-2-Clause','BSD-3-Clause','0BSD','ISC','Zlib','Unicode-3.0','Unicode-DFS-2016','Unlicense','CC0-1.0','BSL-1.0')
function Parse-Primary($state,[string]$pkgName){
    if($state.Index -ge $state.Tokens.Count){throw 'Incomplete SPDX expression'}
    $t=$state.Tokens[$state.Index];$state.Index++
    if($t -ceq '('){
        $v=Parse-Or $state $pkgName
        if($state.Index -ge $state.Tokens.Count -or $state.Tokens[$state.Index] -cne ')'){throw 'Unclosed SPDX parentheses'}
        $state.Index++; return [bool]$v
    }
    if($t -cin @('AND','OR','WITH',')')){throw "Invalid SPDX atom $t"}
    $ok=$allowedAtoms -ccontains $t
    if($t -ceq 'LicenseRef-Slint-Royalty-free-2.0'){
        $ok=$pkgName -match '^(slint($|-)|i-slint-)'
    }
    if($state.Index -lt $state.Tokens.Count -and $state.Tokens[$state.Index] -ceq 'WITH'){
        $state.Index++
        if($state.Index -ge $state.Tokens.Count){throw 'Missing SPDX exception'}
        $exc=$state.Tokens[$state.Index];$state.Index++
        $ok=$ok -and $t -ceq 'Apache-2.0' -and $exc -ceq 'LLVM-exception'
    }
    return [bool]$ok
}
function Parse-And($state,[string]$pkgName){
    $val=Parse-Primary $state $pkgName
    while($state.Index -lt $state.Tokens.Count -and $state.Tokens[$state.Index] -ceq 'AND'){
        $state.Index++; $right=Parse-Primary $state $pkgName; $val=([bool]$val -and [bool]$right)
    }
    return [bool]$val
}
function Parse-Or($state,[string]$pkgName){
    $val=Parse-And $state $pkgName
    while($state.Index -lt $state.Tokens.Count -and $state.Tokens[$state.Index] -ceq 'OR'){
        $state.Index++; $right=Parse-And $state $pkgName; $val=([bool]$val -or [bool]$right)
    }
    return [bool]$val
}
function Test-DeclaredChoice([string]$expression,[string]$pkgName){
    if(!$expression){return $false}
    # The two historical slash forms on crates.io are legacy disjunctions.
    # Normalize only these exact known spellings; arbitrary slash syntax
    # remains review-required. The original declaration is retained.
    if($expression -ceq 'MIT/Apache-2.0'){$expression='MIT OR Apache-2.0'}
    elseif($expression -ceq 'Apache-2.0/MIT'){$expression='Apache-2.0 OR MIT'}
    $tokens=@([regex]::Matches($expression,'[A-Za-z0-9.+-]+|[()]') | ForEach-Object {$_.Value})
    if(($tokens -join '') -cne ($expression -replace '\s','')){return $false}
    $state=@{Tokens=$tokens;Index=0}
    try{$v=Parse-Or $state $pkgName;return ([bool]$v -and $state.Index -eq $tokens.Count)}catch{return $false}
}
# Include unabridged ChasePaw root copyright notices, asset/license texts and
# prototype attribution. Preserve relative paths and exact original bytes.
$projectDir=Join-Path $out 'ChasePaw'
New-Item -ItemType Directory -Force $projectDir | Out-Null
foreach($n in @('LICENSE','NOTICE.md','licenses')){
    $p=Join-Path $repo $n
    if(!(Test-Path -LiteralPath $p)){$issues.Add("Missing original ChasePaw notice: $n");continue}
    Copy-Item -LiteralPath $p -Destination $projectDir -Recurse
}
$prototypeNotice=Join-Path (Get-Location).Path 'NOTICE'
if(Test-Path -LiteralPath $prototypeNotice){Copy-Item -LiteralPath $prototypeNotice -Destination (Join-Path $projectDir 'Prototype-NOTICE.txt')}else{$issues.Add('Missing independent settings prototype NOTICE')}
$projects=@(Get-ChildItem -LiteralPath $projectDir -Recurse -File | Sort-Object FullName | ForEach-Object {
    [ordered]@{path=[IO.Path]::GetRelativePath($out,$_.FullName).Replace('\','/');bytes=$_.Length;sha256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()}
})
$crateOut=Join-Path $out 'runtime-crates'
New-Item -ItemType Directory -Force $crateOut | Out-Null
foreach($id in @($seen|Sort-Object)){
    $p=$packages[$id]
    if($id -ceq $rootId){continue} # own source license preserved above
    $name=[string]$p.name;$ver=[string]$p.version
    $dir=Join-Path $crateOut "$name-$ver"
    if(Test-Path -LiteralPath $dir){$issues.Add("Ambiguous license output for exact package ID $id");continue}
    New-Item -ItemType Directory $dir | Out-Null
    $base=(Get-Item -LiteralPath (Split-Path -Parent $p.manifest_path)).FullName
    $files=@{}
    $noticePattern='^(LICENSE|LICENCE|COPYING|NOTICE|UNLICENSE|COPYRIGHT)'
    foreach($f in Get-ChildItem -LiteralPath $base -File | Where-Object{$_.Name -match $noticePattern}){$files[$f.FullName]=$f}
    foreach($n in @('LICENSES','licenses')){
        $d=Join-Path $base $n
        if(Test-Path -LiteralPath $d -PathType Container){
            foreach($f in Get-ChildItem -LiteralPath $d -Recurse -File){$files[$f.FullName]=$f}
        }
    }
    if($p.license_file){
        $declared=Join-Path $base $p.license_file
        if(Test-Path -LiteralPath $declared -PathType Leaf){
            $f=Get-Item -LiteralPath $declared;$files[$f.FullName]=$f
        }else{$issues.Add("Declared license_file absent: $id / $($p.license_file)")}
    }
    # Some crates keep their license file under doc/ rather than the package root.
    # If no standard license text found, inspect named files recursively, retaining
    # their original relative paths; never synthesize a body from SPDX metadata.
    if(!$files.Count){
        foreach($f in Get-ChildItem -LiteralPath $base -Recurse -File | Where-Object{$_.Name -match $noticePattern}){$files[$f.FullName]=$f}
    }
    $copied=[System.Collections.Generic.List[object]]::new()
    foreach($f in @($files.Values|Sort-Object FullName)){
        $rel=[IO.Path]::GetRelativePath($base,$f.FullName)
        if($rel -eq '..' -or $rel.StartsWith('..\') -or [IO.Path]::IsPathRooted($rel)){$issues.Add("License file outside package directory: $id");continue}
        if(!$f.Length){$issues.Add("Empty license text: $id / $rel");continue}
        $dest=Join-Path $dir $rel
        New-Item -ItemType Directory -Force (Split-Path -Parent $dest)|Out-Null
        Copy-Item -LiteralPath $f.FullName -Destination $dest
        $sourceHash=(Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        $destHash=(Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash.ToLowerInvariant()
        if($sourceHash -cne $destHash){throw "License copy hash mismatch: $id / $rel"}
        $copied.Add([ordered]@{path=$rel.Replace('\','/');bytes=$f.Length;sha256=$sourceHash})
    }
    if(!$copied.Count){$issues.Add("No original license/notice text found: $id")}
    $expression=[string]$p.license
    $choice=Test-DeclaredChoice $expression $name
    if(!$choice){$issues.Add("License expression requires explicit review: $id / $expression")}
    if($expression -match 'LicenseRef-Slint-Royalty-free-2\.0'){
        if(!@($copied|Where-Object{$_.path -match 'Royalty.free.*2\.0'}).Count){
            # Slint may store its license in a generic file name. Check content.
            $royalty=$false
            foreach($rec in $copied){
                if(Select-String -LiteralPath (Join-Path $dir $rec.path) -SimpleMatch 'Slint Royalty-free Desktop, Mobile' -Quiet){$royalty=$true;break}
            }
            if(!$royalty){$issues.Add("Slint royalty-free 2.0 source text missing: $id")}
        }
    }
    # Metadata is evidence only, never treated as an actual license body.
    Set-Content -LiteralPath (Join-Path $dir 'declared-license.txt') -Encoding utf8NoBOM -Value $expression
    $procMacro=@($p.targets|Where-Object{ $_.kind -contains 'proc-macro' }).Count -gt 0
    $records.Add([ordered]@{package_id=$id;name=$name;version=$ver;source=[string]$p.source;declared_license=$expression;allowed_choice=$choice;proc_macro_compile_only=$procMacro;license_files=$copied.ToArray();body_count=$copied.Count})
}
$summary=[ordered]@{target=$Target;root_package_id=$rootId;actual_tree_package_count=$treePairs.Count;resolved_metadata_normal_closure_count=$metadataClosureCount;active_normal_package_count=$seen.Count;metadata_union_only_count=$metadataClosureCount-$seen.Count;active_normal_dependency_count=$seen.Count-1;package_records=$records.Count;project_notices=$projects;dependencies=$records.ToArray();issues=$issues.ToArray();complete=($issues.Count -eq 0 -and $records.Count -eq $seen.Count-1);notes='Locked target cargo tree -e normal active package pairs mapped to unique resolved metadata IDs. Metadata-only feature-union nodes excluded; proc-macros labeled compile-only and conservatively included in notice collection. Each recorded license file is actual crate/source bytes; allowed_choice is a conservative SPDX gate, not legal advice.'}
$summary | ConvertTo-Json -Depth 16 | Set-Content -LiteralPath (Join-Path $out 'runtime-license-manifest.json') -Encoding utf8NoBOM
if(!$summary.complete){$issues|ForEach-Object{Write-Host "LICENSE_GATE_REVIEW: $_"};throw "License collection/review incomplete ($($issues.Count) issues); retain manifest and do not distribute this candidate"}
Write-Host "LICENSE_GATE_PASS exact active-normal IDs=$($seen.Count-1), original license body records=$($records.Count), ChasePaw notices=$($projects.Count)"

