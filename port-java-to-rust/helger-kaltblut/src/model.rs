//! Kaltblut's model: AF relationships, countries, flavors, profiles, metadata and attachments.

/// `EAFRelationship`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfRelationship {
    Data,
    Source,
    Alternative,
    Supplement,
    Unspecified,
}

impl AfRelationship {
    pub fn id(self) -> &'static str {
        match self {
            AfRelationship::Data => "Data",
            AfRelationship::Source => "Source",
            AfRelationship::Alternative => "Alternative",
            AfRelationship::Supplement => "Supplement",
            AfRelationship::Unspecified => "Unspecified",
        }
    }

    /// Case-insensitive, as Helger's `EnumHelper.getFromIDCaseInsensitiveOrNull`.
    pub fn from_id(id: Option<&str>) -> Option<Self> {
        let id = id?;
        [Self::Data, Self::Source, Self::Alternative, Self::Supplement, Self::Unspecified]
            .into_iter()
            .find(|r| java_compat::equals_ignore_case(r.id(), id))
    }
}

/// `EZugferdCountry`: the country whose rules apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Country {
    De,
    Fr,
    Other,
}

impl Country {
    pub fn id(self) -> &'static str {
        match self {
            Country::De => "DE",
            Country::Fr => "FR",
            Country::Other => "OTHER",
        }
    }

    /// DE or FR for those two-letter codes (any case), otherwise OTHER.
    pub fn from_country_code(code: Option<&str>) -> Country {
        let code = code.map(str::trim).unwrap_or_default();
        if code.chars().count() != 2 {
            return Country::Other;
        }
        if code.eq_ignore_ascii_case("DE") {
            Country::De
        } else if code.eq_ignore_ascii_case("FR") {
            Country::Fr
        } else {
            Country::Other
        }
    }
}

/// `EZugferdFlavor`: the XMP extension schema namespace a hybrid PDF uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    Zugferd1,
    Zugferd20Legacy,
    FacturxPrimary,
    Zugferd22Legacy,
    FacturxBrHybrid04,
}

impl Flavor {
    pub const ALL: [Flavor; 5] =
        [Flavor::Zugferd1, Flavor::Zugferd20Legacy, Flavor::FacturxPrimary, Flavor::Zugferd22Legacy, Flavor::FacturxBrHybrid04];

    pub fn namespace_uri(self) -> &'static str {
        match self {
            Flavor::Zugferd1 => "urn:ferd:pdfa:CrossIndustryDocument:invoice:1p0#",
            Flavor::Zugferd20Legacy => "urn:zugferd:pdfa:CrossIndustryDocument:invoice:2p0#",
            Flavor::FacturxPrimary => "urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#",
            Flavor::Zugferd22Legacy => "urn:zugferd:pdfa:CrossIndustryDocument:invoice:1p0#",
            Flavor::FacturxBrHybrid04 => "urn:factur-x:pdfa:CrossIndustryDocument:1p0#",
        }
    }

    pub fn default_embedded_file_name(self) -> &'static str {
        match self {
            Flavor::Zugferd1 => "ZUGFeRD-invoice.xml",
            Flavor::Zugferd20Legacy | Flavor::Zugferd22Legacy => "zugferd-invoice.xml",
            Flavor::FacturxPrimary | Flavor::FacturxBrHybrid04 => "factur-x.xml",
        }
    }

    pub fn from_namespace_uri(uri: &str) -> Option<Flavor> {
        Flavor::ALL.into_iter().find(|f| f.namespace_uri() == uri)
    }
}

/// `EZugferdProfile`: the XMP ConformanceLevel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Minimum,
    BasicWl,
    Basic,
    Comfort,
    En16931,
    Extended,
    Xrechnung,
}

impl Profile {
    const ALL: [Profile; 7] =
        [Profile::Minimum, Profile::BasicWl, Profile::Basic, Profile::Comfort, Profile::En16931, Profile::Extended, Profile::Xrechnung];

    pub fn id(self) -> &'static str {
        match self {
            Profile::Minimum => "MINIMUM",
            Profile::BasicWl => "BASIC WL",
            Profile::Basic => "BASIC",
            Profile::Comfort => "COMFORT",
            Profile::En16931 => "EN 16931",
            Profile::Extended => "EXTENDED",
            Profile::Xrechnung => "XRECHNUNG",
        }
    }

    /// Exact, then case-insensitive, then ignoring spaces and underscores ("EN16931").
    pub fn from_id(id: Option<&str>) -> Option<Profile> {
        let id = id?;
        if let Some(p) = Profile::ALL.into_iter().find(|p| p.id() == id) {
            return Some(p);
        }
        if let Some(p) = Profile::ALL.into_iter().find(|p| java_compat::equals_ignore_case(p.id(), id)) {
            return Some(p);
        }
        let stripped = id.replace([' ', '_'], "");
        Profile::ALL.into_iter().find(|p| java_compat::equals_ignore_case(&p.id().replace(' ', ""), &stripped))
    }
}

/// `HybridMetadata`: what the XMP and the document's /AF say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HybridMetadata {
    pub flavor: Option<Flavor>,
    pub namespace_uri: Option<String>,
    pub xmp_document_type: Option<String>,
    pub xmp_document_file_name: Option<String>,
    pub xmp_version: Option<String>,
    pub profile: Option<Profile>,
    pub raw_profile: Option<String>,
    pub embedded_file_name: Option<String>,
    pub af_relationship: Option<AfRelationship>,
    pub raw_af_relationship: Option<String>,
}

/// `HybridAttachment`: one embedded file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridAttachment {
    pub name: String,
    pub mime_type: Option<String>,
    pub af_relationship: Option<AfRelationship>,
    pub raw_af_relationship: Option<String>,
    pub bytes: Vec<u8>,
    pub is_invoice_xml: bool,
}

/// `HybridXmlContext`: the facts of the embedded invoice XML that gate the country rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridXmlContext {
    /// "CII" or "UBL"; none when the XML could not be read.
    pub syntax: Option<&'static str>,
    pub customization_id: Option<String>,
    pub business_process_type: Option<String>,
    pub seller_vat_country_code: Option<String>,
    pub seller_postal_country_code: Option<String>,
    pub resolved_seller_country: Country,
    pub buyer_vat_country_code: Option<String>,
    pub buyer_postal_country_code: Option<String>,
    pub resolved_buyer_country: Country,
}

impl HybridXmlContext {
    pub const EMPTY: HybridXmlContext = HybridXmlContext {
        syntax: None,
        customization_id: None,
        business_process_type: None,
        seller_vat_country_code: None,
        seller_postal_country_code: None,
        resolved_seller_country: Country::Other,
        buyer_vat_country_code: None,
        buyer_postal_country_code: None,
        resolved_buyer_country: Country::Other,
    };

    /// The buyer's country code as given, by VAT id first.
    pub fn buyer_country_code(&self) -> Option<&str> {
        self.buyer_vat_country_code.as_deref().or(self.buyer_postal_country_code.as_deref())
    }
}

/// `HybridLimits`: the most a PDF and its attachments may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HybridLimits {
    pub max_pdf_bytes: u64,
    pub max_attachment_bytes: u64,
    pub max_aggregate_attachment_bytes: u64,
    pub max_attachment_count: usize,
}
