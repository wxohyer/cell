//! Product publication assembly shared by GUI, connected and local CLI Hosts.
//! The original Session/Publish pipeline owns source reads, compilation and validation.
use cell_blueprint_function::LibraryTarget;
use cell_project::{ProjectRevision, ProjectSessionPort};
use cell_storage::OperationContext;
use serde::{Deserialize, Serialize};

/// Fixed supported product profiles. Labels never grant runtime capabilities.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum PublicationProfile {
    #[default]
    #[serde(rename = "native.raster")]
    NativeRaster,
    #[serde(rename = "web.raster")]
    WebRaster,
}
impl<'de> Deserialize<'de> for PublicationProfile {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ProfileString;
        impl<'de> serde::de::Visitor<'de> for ProfileString {
            type Value = PublicationProfile;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a native.raster or web.raster profile string")
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                value.parse().map_err(E::custom)
            }
        }
        // Unit-enum derive also accepts externally tagged maps. The declared
        // publication wire contract permits only the exact profile string.
        deserializer.deserialize_str(ProfileString)
    }
}
impl PublicationProfile {
    pub const fn id(self) -> &'static str {
        match self {
            Self::NativeRaster => "native.raster",
            Self::WebRaster => "web.raster",
        }
    }
    pub const fn target(self) -> LibraryTarget {
        match self {
            Self::NativeRaster => LibraryTarget::Native,
            Self::WebRaster => LibraryTarget::Web,
        }
    }
    pub const fn from_target(target: LibraryTarget) -> Self {
        match target {
            LibraryTarget::Native => Self::NativeRaster,
            LibraryTarget::Web => Self::WebRaster,
        }
    }
}
impl std::str::FromStr for PublicationProfile {
    type Err = String;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "native.raster" => Ok(Self::NativeRaster),
            "web.raster" => Ok(Self::WebRaster),
            _ => Err("publication profile must be native.raster or web.raster".into()),
        }
    }
}

/// The actual product's immutable builtin/function-profile contract. No execution approval.
pub(crate) fn publication_contracts() -> cell_publish::PublishContracts<'static> {
    cell_publish::PublishContracts {
        builtin_catalog: crate::builtin_function_libraries::catalog(),
        supports_function_profile:
            cell_player::application_runtime_host::supports_function_release_profile,
        authorize_builtin: |catalog, call| {
            crate::builtin_function_libraries::authorize(catalog, call).map_err(|e| e.to_string())
        },
    }
}

/// Build and read back one real `.cellapp` from the original last-saved root.
/// Dirty author state is allowed but never published by this read-only operation.
/// Returned bytes stay in-process; an external delivery Host must retain source
/// evidence and revalidate it at final installation, never encode bytes in IPC.
pub async fn build_saved(
    session: &dyn ProjectSessionPort,
    expected: ProjectRevision,
    profile: PublicationProfile,
    context: OperationContext,
) -> Result<cell_publish::build::RuntimePublication, String> {
    // The application title is saved metadata too. Bind this read to the same
    // caller PR and cursor used by the builder, never to the opening Manifest or
    // a current author settings view.
    let cursor = cell_project::retry_immutable_session_read(
        &context,
        "capture saved publication title source",
        || std::future::ready(session.author_cursor()),
    )
    .await
    .map_err(|error| error.to_string())?;
    let project = session.manifest().project_id;
    let title = {
        let saved = cell_project::retry_immutable_session_read(
            &context,
            "read saved publication title",
            || session.saved_publication_snapshot(project, expected),
        )
        .await
        .map_err(|error| error.to_string())?;
        if saved.project_revision != expected || saved.catalog.project_id != project {
            return Err("saved publication title belongs to a different source".into());
        }
        // Retain only the title, not another complete Catalog beside the build.
        saved.catalog.project_name
    };
    let mut registry = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut registry).map_err(|e| e.to_string())?;
    let specs = blueprint::builtin_operation_specs();
    let publication = cell_publish::build::publish_saved_main(
        session,
        expected,
        cell_publish::build::PublishOptions {
            title,
            target_profile: profile.id().into(),
            target: profile.target(),
            host_specs: &specs,
            contracts: publication_contracts(),
            validate_ui: &|data| {
                cell_ui_eui::lowering::validate_public_slots(
                    &data.nodes,
                    &data.public_slots,
                    &registry,
                )
                .map_err(|error| error.to_string())?;
                cell_ui_eui::lowering::UiTree {
                    root: data.root,
                    nodes: &data.nodes,
                    title: "",
                    stylesheet: &data.stylesheet,
                }
                .validate(&registry, Default::default())
                .map_err(|error| error.to_string())
            },
            limits: Default::default(),
        },
        context,
    )
    .await?;
    if publication.source.author_cursor() != cursor {
        return Err("author source changed while binding the saved publication title".into());
    }
    Ok(publication)
}

/// Recheck the exact built source and its actual closure permissions. All Hosts
/// use this same typed guard; Busy retains the original bounded artifact.
pub fn verify_current(
    session: &dyn ProjectSessionPort,
    publication: &cell_publish::build::RuntimePublication,
) -> Result<(), cell_project::ProjectSessionPortError> {
    publication.source.verify_current(session)
}
