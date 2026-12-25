// From the Rust repository root. No Maven, network or parallel builds.
import {readFileSync as read, writeFileSync as write, mkdirSync, readdirSync, copyFileSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {delimiter} from 'node:path';
import assert from 'node:assert/strict';

const dir='target/feature', tools='tools/feature-parity', data='crates/fakt-core/tests/data';
const jar=process.env.PARITY_CLI||'C:/AI/Fakt-utils-release/facturx-cli/target/fakt-utils-cli-2.4.9.jar';
const env={...process.env,RUST_TEST_THREADS:'2',RAYON_NUM_THREADS:'4',FAKT_UTILS_REFERENCE_DATE:'2026-12-24'};
const run=(exe,args,pipe=false)=>execFileSync(exe,args,{env,stdio:['ignore',pipe?'pipe':'inherit','inherit'],maxBuffer:16<<20});
const cargo=(...args)=>run('cargo',['--offline',args.shift(),'-j','4','-p','fakt-core',...args]);
const test=name=>cargo('test','--test','feature_parity','--','--ignored','--exact',name);
function probe(out,...args){
    const bytes=run('java',['-Xmx820m','-XX:ActiveProcessorCount=1','-Duser.home='+process.cwd()+'/'+dir,
        '-Dpeppolutils.referenceDate=2026-12-24','-cp',dir+delimiter+jar,'FeatureProbe',...args],true);
    if(out)write(dir+'/'+out+'.tsv',bytes);
}
const lines=path=>read(path,'utf8').trimEnd().split(/\r?\n/).sort();
const stage=process.argv[2]||'all';
mkdirSync(dir,{recursive:true});
run('javac',['-J-Xmx256m','-proc:none','-cp',jar,'-d',dir,tools+'/FeatureProbe.java']);
if(['pdf','all'].includes(stage)){
    probe(null,'create');
    test('export_pdf');
    probe(null,'xr');
    cargo('run','--example','vera_corpus','--',dir+'/pdf/good.pdf',dir+'/pdf');
    probe('java','validate','pdf');
    assert.deepEqual(lines(dir+'/java.tsv'),lines(tools+'/pdf.tsv'));
    test('compare_pdf');
    probe('writes','write');
    assert.deepEqual(lines(dir+'/writes.tsv'),lines(tools+'/writes.tsv'));
    test('cross_write');
    probe('cross','validate','rout');
    assert.deepEqual(lines(dir+'/cross.tsv'),lines(dir+'/writes.tsv').filter(row=>!row.endsWith('refused')));
}

if(['convert','all'].includes(stage)){
    cargo('test','--test','rule_parity_java','--','--ignored','--exact','export_inputs');
    test('export_business');
    const dst=dir+'/business/';
    for(const row of lines('target/rule-parity/cases.tsv')){
        const file=row.split('\t')[0]+'.xml';
        copyFileSync('target/rule-parity/'+file,dst+'rule-'+file);
    }
    const full=read(data+'/complete-ubl-invoice.xml','utf8');
    write(dst+'full.xml',full);
    write(dst+'vatdate.xml',full.replace('<cbc:TaxPointDate>2026-01-04</cbc:TaxPointDate>','')
        .replace('</cbc:EndDate>','</cbc:EndDate><cbc:DescriptionCode>35</cbc:DescriptionCode>'));
    const payment=(code,details)=>full.replace(/<cac:PaymentMeans>[^]*?<\/cac:PaymentMeans>/,
        '<cac:PaymentMeans><cbc:PaymentMeansCode>'+code+'</cbc:PaymentMeansCode><cbc:PaymentID>transfer-id</cbc:PaymentID>'+details+'</cac:PaymentMeans>');
    write(dst+'transfer.xml',payment(58,'<cac:PayeeFinancialAccount><cbc:ID>DE111122</cbc:ID><cbc:Name>ACCOUNT-83</cbc:Name><cac:FinancialInstitutionBranch><cbc:ID>TESTBIC</cbc:ID></cac:FinancialInstitutionBranch></cac:PayeeFinancialAccount>'));
    write(dst+'debit.xml',payment(59,'<cac:PaymentMandate><cbc:ID>MANDATE-4</cbc:ID><cac:PayerFinancialAccount><cbc:ID>FR1397</cbc:ID></cac:PayerFinancialAccount></cac:PaymentMandate>'));
    for(const [id,a,b] of [['unicode','item-name','  Huế &amp;  東京 😁  '],['precise','501.01','99999999999999999999.12345678901234567890'],
        ['repeat','PREC-1','PREC-2'],['scheme','schemeID="0060"','schemeID="0060" schemeAgencyID="AGENCY998"'],
        ['type','>380<','>381<'],['spaces','item-desc','one&#xA; two&#x9; three'],['long','PREC-1','😄'.repeat(75)]]){
        assert(full.includes(a)); write(dst+id+'.xml',full.replace(a,b));
    }
    probe('business','convert','business');
    const back=dir+'/reverse/';
    mkdirSync(back,{recursive:true});
    for(const row of lines(dir+'/business.tsv')){
        const [file,,status]=row.split('\t');
        if(status==='ok') copyFileSync(dst+file+'.java',back+file);
    }
    // Mutate each leaf and attribute in isolation, in both syntaxes. Retain rejected inputs too.
    const variant=dir+'/variants/';
    mkdirSync(variant,{recursive:true});
    for(const [prefix,doc] of [['u',full],['c',read(back+'full.xml','utf8')]]){
        let i=0;
        for(const m of doc.matchAll(/<([\w:]+)([^<>]*)>([^<>]+)<\/\1>| ([\w:]+)="([^"]*)"/gu)){
            if(m[4]?.startsWith('xmlns')||m[4]==='encoding'||m[4]==='version')continue;
            const replacements=[];
            if(m[1]){
                replacements.push([m[1],m[3],m.index+m[0].indexOf('>')+1]);
                for(const attr of m[2].matchAll(/ ([\w:]+)="([^"]*)"/gu))
                    replacements.push([attr[1],attr[2],m.index+1+m[1].length+attr.index+attr[1].length+3]);
            } else replacements.push([m[4],m[5],m.index+m[4].length+3]);
            for(const [key,val,pos] of replacements){
                assert.equal(doc.slice(pos,pos+val.length),val);
                const name=prefix+(++i)+'-'+key.split(':').at(-1);
                const value=/^\d{4}-\d\d-\d\d$/.test(val)?'2028-02-29':/DateTimeString/.test(key)?'20280229':
                    /Amount|Quantity|Percent|Numeric|Rate/.test(key)?'935.007100':/Indicator/.test(key)?'1':
                    /BinaryObject/.test(key)?'QUJD':('MARK'+i+'Z');
                write(variant+name+'.xml',doc.slice(0,pos)+value+doc.slice(pos+val.length));
            }
        }
    }
    probe('reverse','convert','reverse');
    probe('variants','convert','variants');
    test('compare_conversion');
    await import('./markers.mjs');
}

if(['redact','all'].includes(stage)){
    const dst=dir+'/redact/';
    mkdirSync(dst,{recursive:true});
    for(const syntax of ['ubl','cii']){
        const doc=read(data+'/anonymize-'+syntax+'.xml','utf8');
        const u=syntax==='ubl';
        const end=u?'</Invoice>':'</rsm:CrossIndustryInvoice>';
        const add=part=>doc.replace(end,part+end);
        const cases={
            baseline:doc,
            remarks:doc.replace('Consulting service','Consulting service<!--PRIVcomment--><?support PRIVpi?>'),
            attribute:doc.replace('schemeID="0002"','schemeID="0002" schemeAgencyName="PRIVagency" schemeURI="https://PRIVurl.example"'),
            embedded:doc.replace('Consulting service','Consulting for Ateliers Dupont SARL / May'),
            custom:add('<p:Client xmlns:p="urn:example" contact="PRIVattribute">PRIVcustomer</p:Client>'),
            attachment:add(u?'<cac:AdditionalDocumentReference><cbc:ID>PRIVid</cbc:ID><cac:Attachment><cbc:EmbeddedDocumentBinaryObject mimeCode="text/plain" filename="PRIVfile" uri="https://PRIVuri">UFJJVnNlY3JldA==</cbc:EmbeddedDocumentBinaryObject></cac:Attachment></cac:AdditionalDocumentReference>':
                '<ram:AdditionalReferencedDocument><ram:AttachmentBinaryObject mimeCode="text/plain" filename="PRIVfile" uri="https://PRIVuri">UFJJVnNlY3JldA==</ram:AttachmentBinaryObject></ram:AdditionalReferencedDocument>'),
            bank:add(u?'<cac:PaymentMeans><cac:CardAccount><cbc:HolderName>PRIVname</cbc:HolderName><cbc:PrimaryAccountNumberID>PRIVcard</cbc:PrimaryAccountNumberID></cac:CardAccount><cac:PayeeFinancialAccount><cbc:Name>PRIVbank</cbc:Name><cac:FinancialInstitutionBranch><cbc:ID>PRIVbic</cbc:ID></cac:FinancialInstitutionBranch></cac:PayeeFinancialAccount></cac:PaymentMeans>':
                '<ram:PayeePartyCreditorFinancialAccount><ram:AccountName>PRIVbank</ram:AccountName><ram:IBANID>PRIViban</ram:IBANID></ram:PayeePartyCreditorFinancialAccount>'),
            contact:u?doc.replace('</cac:Contact>','<cbc:OtherCommunication>PRIVtel</cbc:OtherCommunication></cac:Contact>'):
                doc.replace('</ram:TelephoneUniversalCommunication>','<ram:LocalNumber>PRIVtel</ram:LocalNumber></ram:TelephoneUniversalCommunication>'),
            address:u?doc.replace('</cac:PostalAddress>','<cbc:LocationExtension>PRIVlocation</cbc:LocationExtension></cac:PostalAddress>'):
                doc.replace('</ram:PostalTradeAddress>','<ram:LineSix>PRIVlocation</ram:LineSix></ram:PostalTradeAddress>'),
            person:add(u?'<cac:Person><cbc:ID>PRIVid</cbc:ID><cbc:FirstName>PRIVperson</cbc:FirstName></cac:Person>':
                '<ram:DefinedTradeContact><ram:PersonName>PRIVperson</ram:PersonName><ram:PersonID>PRIVid</ram:PersonID></ram:DefinedTradeContact>'),
            filename:add(u?'<cac:Attachment><cac:ExternalReference><cbc:URI>PRIVuri</cbc:URI><cbc:FileName>PRIVfile</cbc:FileName></cac:ExternalReference></cac:Attachment>':
                '<ram:AdditionalReferencedDocument><ram:URIID>PRIVuri</ram:URIID><ram:Name>PRIVfile</ram:Name></ram:AdditionalReferencedDocument>'),
        };
        for(const [name,xml] of Object.entries(cases))write(dst+syntax+'-'+name+'.xml',xml);
    }
    for(const f of ['full','transfer','debit']){
        copyFileSync(dir+'/business/'+f+'.xml',dst+f+'-ubl.xml');
        copyFileSync(dir+'/reverse/'+f+'.xml',dst+f+'-cii.xml');
    }
    for(const file of readdirSync(dir+'/business').filter(n=>n.startsWith('sample-')&&n.endsWith('.xml')))
        copyFileSync(dir+'/business/'+file,dst+file);
    probe('redact','redact','redact');
    test('compare_redaction');
}
