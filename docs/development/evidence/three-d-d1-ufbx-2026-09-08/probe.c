#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "ufbx.h"

static void require(int ok, const char *what) { if (!ok) { fprintf(stderr,"FAIL %s\n",what); exit(2); } }
static double dist(ufbx_vec3 a, ufbx_vec3 b) { double x=a.x-b.x,y=a.y-b.y,z=a.z-b.z; return sqrt(x*x+y*y+z*z); }
static double quat_error(ufbx_quat a, ufbx_quat b) { double d=fabs(a.x*b.x+a.y*b.y+a.z*b.z+a.w*b.w); return 1.0-fmin(1.0,d); }
static ufbx_load_opts options(int normalize) {
    ufbx_load_opts o={0};
    o.temp_allocator.memory_limit=64*1024*1024;
    o.result_allocator.memory_limit=64*1024*1024;
    o.node_depth_limit=256;
    o.load_external_files=false;
    if (normalize) {
        o.target_axes=ufbx_axes_right_handed_y_up;
        o.target_unit_meters=1.0;
        o.space_conversion=UFBX_SPACE_CONVERSION_ADJUST_TRANSFORMS;
        o.geometry_transform_handling=UFBX_GEOMETRY_TRANSFORM_HANDLING_HELPER_NODES;
        o.inherit_mode_handling=UFBX_INHERIT_MODE_HANDLING_HELPER_NODES;
    }
    return o;
}
static ufbx_scene *load(const char *path,int normalize) {
    ufbx_load_opts o=options(normalize); ufbx_error e={0};
    ufbx_scene *s=ufbx_load_file(path,&o,&e);
    if(!s) { fprintf(stderr,"LOAD_FAIL %s: %.*s\n",path,(int)e.description.length,e.description.data);exit(2); }
    return s;
}
static double bounds_diag(ufbx_scene *s) {
    double lo[3]={INFINITY,INFINITY,INFINITY},hi[3]={-INFINITY,-INFINITY,-INFINITY};size_t seen=0;
    for(size_t n=0;n<s->nodes.count;n++) { ufbx_node *node=s->nodes.data[n]; if(!node->mesh)continue;
        for(size_t v=0;v<node->mesh->vertices.count;v++) {
            ufbx_vec3 p=ufbx_transform_position(&node->geometry_to_world,node->mesh->vertices.data[v]);
            double q[3]={p.x,p.y,p.z}; for(int a=0;a<3;a++){require(isfinite(q[a]),"finite position");lo[a]=fmin(lo[a],q[a]);hi[a]=fmax(hi[a],q[a]);}seen++;
        }
    }
    if(!seen)return 0;
    printf(" bounds=[%.9g %.9g %.9g]..[%.9g %.9g %.9g]",lo[0],lo[1],lo[2],hi[0],hi[1],hi[2]);
    double x=hi[0]-lo[0],y=hi[1]-lo[1],z=hi[2]-lo[2];return sqrt(x*x+y*y+z*z);
}
static void hierarchy(ufbx_scene *s) {
    size_t max_depth=0,empty_parents=0;
    for(size_t n=0;n<s->nodes.count;n++) {ufbx_node *node=s->nodes.data[n],*p=node;size_t d=0;
        while(p->parent){p=p->parent;require(++d<s->nodes.count,"parent chain cycle");if(!p->mesh&&!p->is_root)empty_parents++;}
        require(p==s->root_node,"root chain complete");if(d>max_depth)max_depth=d;
        if(node->parent){ufbx_matrix m=ufbx_matrix_mul(&node->parent->node_to_world,&node->node_to_parent);double err=0;
            for(size_t k=0;k<12;k++)err=fmax(err,fabs(m.v[k]-node->node_to_world.v[k]));require(err<1e-8,"world equals full parent chain");}
    }
    printf(" hierarchy_depth=%zu empty_ancestor_visits=%zu",max_depth,empty_parents);
}
static void animations(ufbx_scene *s) {
    for(size_t k=0;k<s->anim_stacks.count;k++) {ufbx_anim_stack *stack=s->anim_stacks.data[k];ufbx_error e={0};ufbx_bake_opts bo={0};
        bo.temp_allocator.memory_limit=64*1024*1024;bo.result_allocator.memory_limit=64*1024*1024;
        bo.resample_rate=60.0;bo.minimum_sample_rate=60.0;bo.maximum_sample_rate=120.0;
        ufbx_baked_anim *b=ufbx_bake_anim(s,stack->anim,&bo,&e);require(b!=NULL,"animation bake");
        size_t keys=0;double pe=0,qe=0,se=0;
        for(size_t j=0;j<b->nodes.count;j++){ufbx_baked_node *bn=&b->nodes.data[j];ufbx_node *node=s->nodes.data[bn->typed_id];
            keys+=bn->translation_keys.count+bn->rotation_keys.count+bn->scale_keys.count;
            for(int f=0;f<25;f++){double t=stack->time_begin+(stack->time_end-stack->time_begin)*f/24.0;ufbx_transform tr=ufbx_evaluate_transform(stack->anim,node,t);
                if(bn->translation_keys.count)pe=fmax(pe,dist(tr.translation,ufbx_evaluate_baked_vec3(bn->translation_keys,t)));
                if(bn->rotation_keys.count)qe=fmax(qe,quat_error(tr.rotation,ufbx_evaluate_baked_quat(bn->rotation_keys,t)));
                if(bn->scale_keys.count)se=fmax(se,dist(tr.scale,ufbx_evaluate_baked_vec3(bn->scale_keys,t)));
            }
        }
        require(isfinite(pe)&&isfinite(qe)&&isfinite(se),"finite animation error");
        // These acceptance thresholds apply only to the selected official spike fixtures.
        // Production import tolerances need a separate format/quality policy.
        require(pe<=1e-6,"fixture baked translation error <= 1e-6 meters");
        require(qe<=1e-8,"fixture baked quaternion 1-abs(dot) error <= 1e-8");
        require(se<=1e-6,"fixture baked scale error <= 1e-6");
        printf("\n ANIM name=%.*s layers=%zu t=[%.9g %.9g] baked_nodes=%zu keys=%zu sample25_pos_error=%.9g quat_1absdot_error=%.9g scale_error=%.9g",(int)stack->name.length,stack->name.data,stack->layers.count,stack->time_begin,stack->time_end,b->nodes.count,keys,pe,qe,se);
        ufbx_evaluate_opts eo={0};eo.temp_allocator.memory_limit=64*1024*1024;eo.result_allocator.memory_limit=64*1024*1024;
        ufbx_scene *evaluated=ufbx_evaluate_scene(s,stack->anim,(stack->time_begin+stack->time_end)*.5,&eo,&e);require(evaluated!=NULL,"scene evaluation");hierarchy(evaluated);ufbx_free_scene(evaluated);
        ufbx_free_baked_anim(b);
    }
}
static void known_values(void) {
    ufbx_scene *p=load("data/maya_pivots_7500_ascii.fbx",0);ufbx_node *cube=ufbx_find_node(p,"pCube1");require(cube!=NULL,"pivot cube");
    ufbx_vec3 ref={.x=.7211236250,.y=1.8317762500,.z=-.6038020000};double err=dist(cube->local_transform.translation,ref);require(err<1e-6,"official pivot reference");printf("KNOWN pivot_translation_error=%.9g\n",err);ufbx_free_scene(p);
    ufbx_scene *s=load("data/maya_anim_linear_7700_ascii.fbx",0);cube=ufbx_find_node(s,"pCube1");require(cube!=NULL,"animation cube");
    double times[]={0.0,2.0/24.0,8.0/24.0,12.0/24.0};ufbx_vec3 refs[]={{.x=0,.y=0,.z=0},{.x=.5,.y=2,.z=0},{.x=2,.y=0,.z=0},{.x=2,.y=0,.z=2}};
    for(size_t i=0;i<4;i++){ufbx_transform t=ufbx_evaluate_transform(s->anim,cube,times[i]);double e=dist(t.translation,refs[i]);require(e<1e-6,"official animation key reference");printf("KNOWN anim_t=%.9g translation=[%.9g %.9g %.9g] error=%.9g\n",times[i],t.translation.x,t.translation.y,t.translation.z,e);}
    ufbx_free_scene(s);
}
int main(int argc,char **argv) {
    printf("ufbx_header=%u source=%u\n",(unsigned)UFBX_VERSION,(unsigned)ufbx_source_version);
    require(UFBX_VERSION==ufbx_source_version,"source/header version");
    for(int a=1;a<argc;a++) {ufbx_scene *raw=load(argv[a],0),*s=load(argv[a],1);
        printf("FILE %s fbx=%u ascii=%d nodes=%zu meshes=%zu skins=%zu anim_stacks=%zu raw_unit_m=%.9g result_bytes=%zu temp_bytes=%zu warnings=%zu\n",argv[a],s->metadata.version,s->metadata.ascii,s->nodes.count,s->meshes.count,s->skin_deformers.count,s->anim_stacks.count,raw->settings.unit_meters,s->metadata.result_memory_used,s->metadata.temp_memory_used,s->metadata.warnings.count);
        printf(" RAW");double r=bounds_diag(raw);printf("\n METERS_RH_YUP");double c=bounds_diag(s);hierarchy(s);
        double error=fabs(c-r*raw->settings.unit_meters);require(error<1e-6*fmax(1.0,c),"unit/axis AABB diagonal conversion");printf(" diagonal_m_error=%.9g\n",error);
        animations(s);printf("\n");ufbx_free_scene(raw);ufbx_free_scene(s);
    }
    known_values();printf("PASS official_static_hierarchy_units_animations_and_key_references\n");return 0;
}
