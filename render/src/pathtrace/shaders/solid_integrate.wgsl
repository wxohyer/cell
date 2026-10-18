var<private> solid_origin_inside:bool;
alias ShadowQTriangle=array<ShadowQPoint,3>;
fn shadow_q_point(value:vec3<f32>)->ShadowQPoint {
 return ShadowQPoint(solid_q(value.x),solid_q(value.y),solid_q(value.z));
}
fn shadow_q_finite(value:vec2<f32>)->bool {
 return (bitcast<u32>(value.x)&0x7f800000u)!=0x7f800000u && (bitcast<u32>(value.y)&0x7f800000u)!=0x7f800000u;
}
fn shadow_q_point_finite(value:ShadowQPoint)->bool {
 for(var i=0u;i<3u;i++) {
  if !shadow_q_finite(value[i]) {return false;}
 }
 return true;
}
fn shadow_q_magnitude(value:ShadowQPoint)->f32 {
 var magnitude=0.0;
 for(var i=0u;i<3u;i++) {magnitude=max(magnitude,max(abs(value[i].x),abs(value[i].y)));}
 return magnitude;
}
fn shadow_q_scaled(value:ShadowQPoint,divisor:f32)->ShadowQPoint {
 var result=value;
 for(var i=0u;i<3u;i++) {result[i]/=divisor;}
 return result;
}
fn shadow_q_difference(a:ShadowQPoint,b:ShadowQPoint)->ShadowQPoint {
 var result:ShadowQPoint;
 for(var i=0u;i<3u;i++) {result[i]=solid_qsub(a[i],b[i]);}
 return result;
}
fn shadow_triangle_points(triangle:Triangle)->ShadowQTriangle {
 var result:ShadowQTriangle;
 for(var i=0u;i<3u;i++) {result[i]=shadow_q_point(triangle.positions[i].xyz);}
 return result;
}
fn shadow_forward_points(ray:Ray,source:ShadowQTriangle)->ShadowQTriangle {
 var result:ShadowQTriangle;
 for(var i=0u;i<3u;i++) {result[i]=shadow_transform_point(ray.shadow_forward_rows,source[i]);}
 return result;
}
fn shadow_float_down(value:f32)->f32 {
 if value==0.0 {return bitcast<f32>(0x80000001u);}
 let bits=bitcast<u32>(value);
 return bitcast<f32>(select(bits+1u,bits-1u,value>0.0));
}
fn shadow_float_up(value:f32)->f32 {
 if value==0.0 {return bitcast<f32>(1u);}
 let bits=bitcast<u32>(value);
 return bitcast<f32>(select(bits-1u,bits+1u,value>0.0));
}
fn shadow_q_lower(value:vec2<f32>)->f32 {
 if value.y<0.0 {return shadow_float_down(value.x);}
 return value.x;
}
fn shadow_q_upper(value:vec2<f32>)->f32 {
 if value.y>0.0 {return shadow_float_up(value.x);}
 return value.x;
}
// Directed bounds of a packed forward affine box. Each product/add has two
// f32 inputs and an observed q residual before rounding outward. This is only
// broadphase enclosure, never a primitive/endpoint tolerance or a shorter ray.
fn shadow_forward_bounds(ray:Ray,node:BvhNode)->array<ShadowQPoint,2> {
 var lower:ShadowQPoint;var upper:ShadowQPoint;
 for(var axis=0u;axis<3u;axis++) {
  let row=ray.shadow_forward_rows[axis];var lo=row.w;var hi=row.w;
  for(var component=0u;component<3u;component++) {
   let a=select(node.minimum[component],node.maximum[component],row[component]<0.0);
   let b=select(node.maximum[component],node.minimum[component],row[component]<0.0);
   let product_lo=solid_qmul(solid_q(row[component]),solid_q(a));
   let product_hi=solid_qmul(solid_q(row[component]),solid_q(b));
   lo=shadow_q_lower(solid_qadd(solid_q(lo),solid_q(shadow_q_lower(product_lo))));
   hi=shadow_q_upper(solid_qadd(solid_q(hi),solid_q(shadow_q_upper(product_hi))));
  }
  lower[axis]=solid_q(lo);upper[axis]=solid_q(hi);
 }
 return array<ShadowQPoint,2>(lower,upper);
}
fn shadow_segment_limit(ray:Ray,maximum:f32)->vec2<f32> {
 // Original finite query uses exactly tau=1. Do not round an endpoint through
 // normalized direction*distance, or shrink it by an ULP/epsilon band.
 if maximum>=ray.shadow_world_distance {return solid_q(1.0);}
 return solid_qdiv(solid_q(maximum),solid_q(ray.shadow_world_distance));
}
fn shadow_segment_box_near(ray:Ray,node:BvhNode,maximum:f32)->f32 {
 if !shadow_q_point_finite(ray.shadow_origin_q) || !shadow_q_point_finite(ray.shadow_endpoint_q) {
  shadow_query_fault|=16u;return -1.0;
 }
 let bounds=shadow_forward_bounds(ray,node);
 if !shadow_q_point_finite(bounds[0]) || !shadow_q_point_finite(bounds[1]) {shadow_query_fault|=16u;return -1.0;}
 let magnitude=max(shadow_q_magnitude(ray.shadow_origin_q),max(shadow_q_magnitude(ray.shadow_endpoint_q),max(shadow_q_magnitude(bounds[0]),shadow_q_magnitude(bounds[1]))));
 let divisor=geometry_scale(magnitude);
 let origin=shadow_q_scaled(ray.shadow_origin_q,divisor);
 let endpoint=shadow_q_scaled(ray.shadow_endpoint_q,divisor);
 let direction=shadow_q_difference(endpoint,origin);
 var near=solid_q(0.0);var far=shadow_segment_limit(ray,maximum);
 for(var axis=0u;axis<3u;axis++) {
  let lower=bounds[0][axis]/divisor;let upper=bounds[1][axis]/divisor;
  let origin_lower=solid_qsign(solid_qsub(origin[axis],lower));let origin_upper=solid_qsign(solid_qsub(origin[axis],upper));
  let end_lower=solid_qsign(solid_qsub(endpoint[axis],lower));let end_upper=solid_qsign(solid_qsub(endpoint[axis],upper));
  if (origin_lower<0 && end_lower<0) || (origin_upper>0 && end_upper>0) {return -1.0;}
  // Only divide at planes actually crossed inside the segment. A tiny delta
  // wholly within a slab needs no enormous, irrelevant reciprocal.
  if origin_lower<0 || origin_upper>0 {
   let boundary=select(lower,upper,origin_upper>0);
   let enter=solid_qdiv(solid_qsub(boundary,origin[axis]),direction[axis]);
   if !shadow_q_finite(enter) {shadow_query_fault|=16u;return -1.0;}
   if solid_qsign(solid_qsub(enter,near))>0 {near=enter;}
  }
  if end_lower<0 || end_upper>0 {
   let boundary=select(lower,upper,end_upper>0);
   let exit=solid_qdiv(solid_qsub(boundary,origin[axis]),direction[axis]);
   if !shadow_q_finite(exit) {shadow_query_fault|=16u;return -1.0;}
   if solid_qsign(solid_qsub(exit,far))<0 {far=exit;}
  }
  if solid_qsign(solid_qsub(near,far))>0 {return -1.0;}
 }
 // Inclusive broadphase; the primitive alone enforces the open endpoint.
 let world_near=solid_qmul(near,solid_q(ray.shadow_world_distance));
 if !shadow_q_finite(world_near) {shadow_query_fault|=16u;return -1.0;}
 // Directed lower bounding applies to broadphase ordering only. Primitive
 // tau<1 and every real near-end blocker remain untouched by this rounding.
 if world_near.x>0.0 && world_near.y<0.0 {return bitcast<f32>(bitcast<u32>(world_near.x)-1u);}
 return world_near.x;
}
fn shadow_q_plane_distance(origin:ShadowQPoint,direction:ShadowQPoint,points:ShadowQTriangle)->SolidPlaneDistance {
 let a=shadow_q_difference(points[1],points[0]);let b=shadow_q_difference(points[2],points[0]);
 var normal:ShadowQPoint;
 normal[0]=solid_qsub(solid_qmul(a[1],b[2]),solid_qmul(a[2],b[1]));
 normal[1]=solid_qsub(solid_qmul(a[2],b[0]),solid_qmul(a[0],b[2]));
 normal[2]=solid_qsub(solid_qmul(a[0],b[1]),solid_qmul(a[1],b[0]));
 var numerator=solid_q(0.0);var denominator=solid_q(0.0);
 for(var axis=0u;axis<3u;axis++) {
  numerator=solid_qadd(numerator,solid_qmul(normal[axis],solid_qsub(points[0][axis],origin[axis])));
  denominator=solid_qadd(denominator,solid_qmul(normal[axis],direction[axis]));
 }
 return SolidPlaneDistance(numerator,denominator);
}
fn shadow_segment_triangle_hit(ray:Ray,local_source:ShadowQTriangle,source_index:u32,maximum:f32,double_sided:u32,allow_zero:bool)->vec3<f32> {
 let source=shadow_forward_points(ray,local_source);
 var magnitude=max(shadow_q_magnitude(ray.shadow_origin_q),shadow_q_magnitude(ray.shadow_endpoint_q));
 for(var i=0u;i<3u;i++) {
  if !shadow_q_point_finite(source[i]) {shadow_query_fault|=16u;return vec3<f32>(-1.0);}
  magnitude=max(magnitude,shadow_q_magnitude(source[i]));
 }
 if !shadow_q_point_finite(ray.shadow_origin_q) || !shadow_q_point_finite(ray.shadow_endpoint_q) {shadow_query_fault|=16u;return vec3<f32>(-1.0);}
 let divisor=geometry_scale(magnitude);
 let origin=shadow_q_scaled(ray.shadow_origin_q,divisor);let endpoint=shadow_q_scaled(ray.shadow_endpoint_q,divisor);
 let direction=shadow_q_difference(endpoint,origin);var points:ShadowQTriangle;
 for(var i=0u;i<3u;i++) {points[i]=shadow_q_scaled(source[i],divisor);}
 var plane=shadow_q_plane_distance(origin,direction,points);
 // Preserve authored local culling/outward orientation under a mirrored
 // forward transform, matching the existing inverse-transpose normal policy.
 if ray.shadow_mirrored!=0u {plane.numerator=-plane.numerator;plane.denominator=-plane.denominator;}
 if !shadow_q_finite(plane.numerator) || !shadow_q_finite(plane.denominator) {shadow_query_fault|=16u;return vec3<f32>(-1.0);}
 let crossing=solid_qsign(plane.denominator);
 if crossing==0 || (double_sided==0u && crossing>=0) {return vec3<f32>(-1.0);}
 var kz=0u;
 for(var i=1u;i<3u;i++) {
  if abs(direction[i].x)+abs(direction[i].y)>abs(direction[kz].x)+abs(direction[kz].y) {kz=i;}
 }
 if solid_qsign(direction[kz])==0 {shadow_query_fault|=16u;return vec3<f32>(-1.0);}
 var kx=(kz+1u)%3u;var ky=(kx+1u)%3u;
 if solid_qsign(direction[kz])<0 {let old=kx;kx=ky;ky=old;}
 var projected:array<array<vec2<f32>,2>,3>;
 for(var i=0u;i<3u;i++) {
  let relative=shadow_q_difference(points[i],origin);
  projected[i]=array<vec2<f32>,2>(solid_qsub(solid_qmul(relative[kx],direction[kz]),solid_qmul(relative[kz],direction[kx])),solid_qsub(solid_qmul(relative[ky],direction[kz]),solid_qmul(relative[kz],direction[ky])));
 }
 let e0=solid_edge(projected[1],projected[2]);let e1=solid_edge(projected[2],projected[0]);let e2=solid_edge(projected[0],projected[1]);
 if !shadow_q_finite(e0) || !shadow_q_finite(e1) || !shadow_q_finite(e2) {shadow_query_fault|=16u;return vec3<f32>(-1.0);}
 let s0=solid_qsign(e0);let s1=solid_qsign(e1);let s2=solid_qsign(e2);
 if min(s0,min(s1,s2))<0 && max(s0,max(s1,s2))>0 {return vec3<f32>(-1.0);}
 let zero_count=u32(s0==0)+u32(s1==0)+u32(s2==0);
 if zero_count==1u && !allow_zero && source_index!=NONE {
  let triangle=triangles[source_index];let edge=select(select(2u,1u,s1==0),0u,s0==0);
  let tags=vec3<f32>(triangle.positions[1].w,triangle.positions[2].w,triangle.normals[1].w);
  if tags[edge]>0.0 {
   var adjacent=shadow_forward_points(ray,shadow_triangle_points(triangles[u32(tags[edge])-1u]));
   for(var i=0u;i<3u;i++) {adjacent[i]=shadow_q_scaled(adjacent[i],divisor);}
   var other=solid_qsign(shadow_q_plane_distance(origin,direction,adjacent).denominator);
   if ray.shadow_mirrored!=0u {other=-other;}
   if (crossing<0 && other>=0) || (crossing>0 && other<=0) {return vec3<f32>(-1.0);}
  }
 }
 let determinant=solid_qadd(solid_qadd(e0,e1),e2);
 if solid_qsign(determinant)==0 {shadow_query_fault|=16u;return vec3<f32>(-1.0);}
 let tau=solid_qdiv(plane.numerator,plane.denominator);
 if !shadow_q_finite(tau) {shadow_query_fault|=16u;return vec3<f32>(-1.0);}
 let zero_allowed=allow_zero && CELL_SOLID_TRANSPORT && source_index!=NONE;
 if solid_qsign(tau)<0 || (!zero_allowed && solid_qsign(tau)==0)
  || solid_qsign(solid_qsub(tau,solid_q(1.0)))>=0
  || solid_qsign(solid_qsub(tau,shadow_segment_limit(ray,maximum)))>=0 {return vec3<f32>(-1.0);}
 let distance=solid_qmul(tau,solid_q(ray.shadow_world_distance));
 if !shadow_q_finite(distance) {shadow_query_fault|=16u;return vec3<f32>(-1.0);}
 return vec3<f32>(distance.x,solid_qdiv(e1,determinant).x,solid_qdiv(e2,determinant).x);
}
fn shadow_segment_rectangle_hit(ray:Ray,light:Light,maximum:f32)->vec3<f32> {
 let a=shadow_q_point(light.p0.xyz);var b=a;var c=a;var d=a;
 for(var i=0u;i<3u;i++) {
  b[i]=solid_qadd(a[i],solid_q(light.p1[i]));
  c[i]=solid_qadd(b[i],solid_q(light.p2[i]));
  d[i]=solid_qadd(a[i],solid_q(light.p2[i]));
 }
 let first=shadow_segment_triangle_hit(ray,ShadowQTriangle(a,b,c),NONE,maximum,1u,false);
 let second=shadow_segment_triangle_hit(ray,ShadowQTriangle(a,c,d),NONE,maximum,1u,false);
 if first.x>0.0 && (second.x<0.0 || first.x<=second.x) {return vec3<f32>(first.x,first.y+first.z,first.z);}
 if second.x>0.0 {return vec3<f32>(second.x,second.y,second.y+second.z);}
 return vec3<f32>(-1.0);
}
// Conservative traversal boxes may visit extra nodes, but primitive tests
// still enforce exact shared-edge signs and t. This does not inflate surfaces.
fn solid_box_near(ray:Ray,node:BvhNode,maximum:f32)->f32 {
 let size=node.maximum.xyz-node.minimum.xyz;
 let magnitude=max(abs(node.minimum.xyz),abs(node.maximum.xyz));
 let scale=max(max(max(size.x,size.y),size.z),max(max(magnitude.x,magnitude.y),magnitude.z));
 let padding=max(scale*0.00000095367431640625,1e-20);
 let lower=node.minimum.xyz-vec3<f32>(padding);let upper=node.maximum.xyz+vec3<f32>(padding);
 var near=0.0;var far=maximum;
 for(var axis=0u;axis<3u;axis++) {
  let d=ray.direction[axis];let o=ray.origin[axis];
  if d==0.0 {if o<lower[axis] || o>upper[axis] {return -1.0;}}
  else {let a=(lower[axis]-o)/d;let b=(upper[axis]-o)/d;near=max(near,min(a,b));far=min(far,max(a,b));if near>far {return -1.0;}}
 }
 if far<near {return -1.0;}return near;
}
// Shared-edge coherent sheared intersection for qualified closed glass scenes.
// Every shared projected vertex has the same arithmetic, and opposite edge
// orders use separately observed f32 products. No epsilon admits outside hits.
fn solid_qsign(x:vec2<f32>)->i32 {
 if x.x>0.0 || (x.x==0.0 && x.y>0.0) {return 1;}
 if x.x<0.0 || (x.x==0.0 && x.y<0.0) {return -1;}return 0;
}
fn solid_edge(a:array<vec2<f32>,2>,b:array<vec2<f32>,2>)->vec2<f32> {
 return solid_qsub(solid_qmul(a[0],b[1]),solid_qmul(a[1],b[0]));
}
struct SolidPlaneDistance { numerator:vec2<f32>, denominator:vec2<f32> }
fn solid_plane_distance(ray:Ray,tri:Triangle)->SolidPlaneDistance {
 // Plane distance preserves an exact boundary origin; weighted vertex
 // distances can leave a tiny positive residual after cancellation at t=0.
 var v1:array<vec2<f32>,3>;var v2:array<vec2<f32>,3>;
 for(var axis=0u;axis<3u;axis++) {
  v1[axis]=solid_qsub(solid_q(tri.positions[1][axis]),solid_q(tri.positions[0][axis]));
  v2[axis]=solid_qsub(solid_q(tri.positions[2][axis]),solid_q(tri.positions[0][axis]));
 }
 var plane:array<vec2<f32>,3>;
 plane[0]=solid_qsub(solid_qmul(v1[1],v2[2]),solid_qmul(v1[2],v2[1]));
 plane[1]=solid_qsub(solid_qmul(v1[2],v2[0]),solid_qmul(v1[0],v2[2]));
 plane[2]=solid_qsub(solid_qmul(v1[0],v2[1]),solid_qmul(v1[1],v2[0]));
 var numerator=solid_q(0.0);var denominator=solid_q(0.0);
 for(var axis=0u;axis<3u;axis++) {
  numerator=solid_qadd(numerator,solid_qmul(plane[axis],solid_qsub(solid_q(tri.positions[0][axis]),solid_q(ray.origin[axis]))));
  denominator=solid_qadd(denominator,solid_qmul(plane[axis],solid_q(ray.direction[axis])));
 }
 return SolidPlaneDistance(numerator,denominator);
}
fn solid_scaled_triangle(source:Triangle,divisor:f32)->Triangle {
 var tri=source;
 for(var i=0u;i<3u;i++) {tri.positions[i]=vec4<f32>(tri.positions[i].xyz/divisor,tri.positions[i].w);}
 return tri;
}
fn solid_crossing_distance(ray:Ray,tri:Triangle)->SolidPlaneDistance {
 if ray.shadow_endpoint_light!=NONE {
  var points=shadow_forward_points(ray,shadow_triangle_points(tri));
  var magnitude=max(shadow_q_magnitude(ray.shadow_origin_q),shadow_q_magnitude(ray.shadow_endpoint_q));
  for(var i=0u;i<3u;i++) {magnitude=max(magnitude,shadow_q_magnitude(points[i]));}
  let divisor=geometry_scale(magnitude);
  let origin=shadow_q_scaled(ray.shadow_origin_q,divisor);let endpoint=shadow_q_scaled(ray.shadow_endpoint_q,divisor);
  for(var i=0u;i<3u;i++) {points[i]=shadow_q_scaled(points[i],divisor);}
  var plane=shadow_q_plane_distance(origin,shadow_q_difference(endpoint,origin),points);
  if ray.shadow_mirrored!=0u {plane.numerator=-plane.numerator;plane.denominator=-plane.denominator;}
  return plane;
 }
 let e1=tri.positions[1].xyz-tri.positions[0].xyz;let e2=tri.positions[2].xyz-tri.positions[0].xyz;
 if geometry_scale_risk(max_abs3(e1)) || geometry_scale_risk(max_abs3(e2)) || geometry_scale_risk(max_abs3(ray.direction)) {
  let extent=max(max_abs3(tri.positions[0].xyz),max(max_abs3(tri.positions[1].xyz),max_abs3(tri.positions[2].xyz)));
  let divisor=geometry_scale(max(extent,max(max_abs3(ray.origin),max_abs3(ray.direction))));
  var local=ray;local.origin=ray.origin/divisor;local.direction=ray.direction/divisor;
  return solid_plane_distance(local,solid_scaled_triangle(tri,divisor));
 }
 return solid_plane_distance(ray,tri);
}
fn solid_triangle_hit(ray:Ray,index:u32,maximum:f32,double_sided:u32,allow_zero:bool)->vec3<f32> {
 let tri=triangles[index];
 if ray.shadow_endpoint_light!=NONE {return shadow_segment_triangle_hit(ray,shadow_triangle_points(tri),index,maximum,double_sided,allow_zero);}
 let e1=tri.positions[1].xyz-tri.positions[0].xyz;let e2=tri.positions[2].xyz-tri.positions[0].xyz;
 if geometry_scale_risk(max_abs3(e1)) || geometry_scale_risk(max_abs3(e2)) || geometry_scale_risk(max_abs3(ray.direction)) {
  // q arithmetic extends precision, not exponent range. A common exact power
  // of two keeps its signs/shared-edge/allow_zero rules and the original t.
  let extent=max(max_abs3(tri.positions[0].xyz),max(max_abs3(tri.positions[1].xyz),max_abs3(tri.positions[2].xyz)));
  let divisor=geometry_scale(max(extent,max(max_abs3(ray.origin),max_abs3(ray.direction))));
  var local=ray;local.origin=ray.origin/divisor;local.direction=ray.direction/divisor;
  return solid_triangle_hit_scaled(local,solid_scaled_triangle(tri,divisor),maximum,double_sided,allow_zero,divisor);
 }
 return solid_triangle_hit_scaled(ray,tri,maximum,double_sided,allow_zero,1.0);
}
fn solid_triangle_hit_scaled(ray:Ray,tri:Triangle,maximum:f32,double_sided:u32,allow_zero:bool,coordinate_scale:f32)->vec3<f32> {
 let normal=cross(tri.positions[1].xyz-tri.positions[0].xyz,tri.positions[2].xyz-tri.positions[0].xyz);
 if double_sided==0u && dot(normal,ray.direction)>=0.0 {return vec3<f32>(-1.0);}
 let ad=abs(ray.direction);var kz=0u;if ad.y>ad.x {kz=1u;}if ad.z>ad[kz] {kz=2u;}
 if ray.direction[kz]==0.0 {return vec3<f32>(-1.0);}
 var kx=(kz+1u)%3u;var ky=(kx+1u)%3u;
 if ray.direction[kz]<0.0 {let old=kx;kx=ky;ky=old;}
 let dk=solid_q(ray.direction[kz]);let dx=solid_q(ray.direction[kx]);let dy=solid_q(ray.direction[ky]);
 var projected:array<array<vec2<f32>,2>,3>;
 for(var i=0u;i<3u;i++) {
  let x=solid_qsub(solid_q(tri.positions[i][kx]),solid_q(ray.origin[kx]));
  let y=solid_qsub(solid_q(tri.positions[i][ky]),solid_q(ray.origin[ky]));
  let z=solid_qsub(solid_q(tri.positions[i][kz]),solid_q(ray.origin[kz]));
  // Homogeneous shear avoids a rounded direction ratio moving an exact edge.
  projected[i]=array<vec2<f32>,2>(solid_qsub(solid_qmul(x,dk),solid_qmul(z,dx)),solid_qsub(solid_qmul(y,dk),solid_qmul(z,dy)));

 }
 let e0=solid_edge(projected[1],projected[2]);let e1=solid_edge(projected[2],projected[0]);let e2=solid_edge(projected[0],projected[1]);
 let s0=solid_qsign(e0);let s1=solid_qsign(e1);let s2=solid_qsign(e2);
 if min(s0,min(s1,s2))<0 && max(s0,max(s1,s2))>0 {return vec3<f32>(-1.0);}
 // A single exact shared-edge hit whose adjacent outward faces have opposite
 // crossing signs is a zero-thickness tangential contact. It changes no medium.
 // This uses prepared adjacency, no distance epsilon or stack-error fallback.
 let zero_count=u32(s0==0)+u32(s1==0)+u32(s2==0);
 if zero_count==1u && !allow_zero {
  let edge=select(select(2u,1u,s1==0),0u,s0==0);
  let tags=vec3<f32>(tri.positions[1].w,tri.positions[2].w,tri.normals[1].w);
  if tags[edge]>0.0 {
   let adjacent=solid_scaled_triangle(triangles[u32(tags[edge])-1u],coordinate_scale);
   let adjacent_normal=cross(adjacent.positions[1].xyz-adjacent.positions[0].xyz,adjacent.positions[2].xyz-adjacent.positions[0].xyz);
   let side=solid_qsign(solid_plane_distance(ray,tri).denominator);let other=solid_qsign(solid_plane_distance(ray,adjacent).denominator);
   if (side<0 && other>=0) || (side>0 && other<=0) {return vec3<f32>(-1.0);}
  }
 }
 let det=solid_qadd(solid_qadd(e0,e1),e2);if solid_qsign(det)==0 {return vec3<f32>(-1.0);}
 let plane_distance=solid_plane_distance(ray,tri);
 if solid_qsign(plane_distance.denominator)==0 {return vec3<f32>(-1.0);}
 let t=solid_qdiv(plane_distance.numerator,plane_distance.denominator);
 if solid_qsign(t)<0 || (!allow_zero && solid_qsign(t)==0) || solid_qsign(solid_qsub(t,solid_q(maximum)))>=0 {return vec3<f32>(-1.0);}
 return vec3<f32>(t.x,solid_qdiv(e1,det).x,solid_qdiv(e2,det).x);
}
// Frozen closed dielectric path. Only successful transmission changes medium.
// Ordinary visibility blocks glass; no straight-shadow or caustic approximation.
fn integrate_solid(initial:Ray,key:SampleKey)->ThinPathSample {
 var window=ray_interval_none();var ray=initial;var throughput=vec3<f32>(1.0);var radiance=vec3<f32>(0.0);
 var previous_pdf=0.0;var previous_delta=false;var diffuse_depth=0u;var glossy_depth=0u;
 var volume_anchor=false;var anchor_position=vec3<f32>(0.0);var anchor_direction=vec3<f32>(0.0);
 var medium_count=0u;var owners:array<u32,8>;var indices:array<f32,8>;var sigma:array<vec3<f32>,8>;
 var albedo=vec4<f32>(0.0);var normal=vec4<f32>(0.0);
 for(var depth=0u;depth<p.settings.y;depth++) {
  var maximum=FAR;if depth==0u {maximum=primary_maximum(ray.direction);}
  solid_origin_inside=false;
  for(var j=0u;j<medium_count;j++) {if owners[j]==window.excluded_instance {solid_origin_inside=true;}}
  let hit=trace_scene_interval(ray,maximum,depth>0u,window);
  let group=2u+4u*depth;
  if medium_count>0u {
   if hit.kind==0u {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
   let medium_material=load_material(load_instance(owners[medium_count-1u]).header.y);
   if medium_material.flags.z==2u {
    let flight_randoms=sample_group(key,SAMPLE_BEAUTY,group+3u,p.sampling.x);
    let flight=subsurface_flight(sigma[medium_count-1u],medium_material.base_color.xyz,hit.distance,flight_randoms.xy);
    for(var c=0u;c<3u;c++) {
     let product=thin_bsdf_checked_product(throughput[c],flight.weight[c]);
     if product.fault_mask!=0u {return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);}throughput[c]=product.value;
    }
    if !all(throughput<vec3<f32>(1e25)) || any(throughput<vec3<f32>(0.0)) {return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);}
    if all(throughput==vec3<f32>(0.0)) {break;}
    if flight.collision {
     if depth+1u>=p.settings.y || diffuse_depth>=p.settings.z {break;}
     diffuse_depth++;
     let position=ray.origin+ray.direction*flight.distance;
     let light_randoms=sample_group(key,SAMPLE_BEAUTY,group,p.sampling.x);
     let direct=sample_light(position,light_randoms);
     if direct.pdf>0.0 && any(direct.radiance>vec3<f32>(0.0)) {
      let phase=subsurface_phase_pdf(ray.direction,direct.direction,medium_material.coat_factors.x);
      let boundary_budget=min(p.settings.y-depth-2u,p.settings.w-glossy_depth);
      let connection=subsurface_connection(position,direct,
       medium_count,owners,indices,sigma,boundary_budget,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth));
      if connection.fault!=0u {return thin_failure_sample(albedo,normal,connection.fault);}
      var weight=1.0;if direct.delta==0u {weight=power_heuristic(direct.pdf,phase);}
      let physical=thin_nee_physical(throughput,vec3<f32>(phase),direct.radiance,connection.attenuation,1.0,direct.pdf);
      if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
      let sum=thin_radiance_add(radiance,physical.value,weight);
      if sum.failure_mask!=0u {return thin_failure_sample(albedo,normal,sum.failure_mask);}radiance=sum.value;
     }
     let phase_randoms=sample_group(key,SAMPLE_BEAUTY,group+1u,p.sampling.x);
     let direction=subsurface_phase(ray.direction,medium_material.coat_factors.x,phase_randoms.xy);
     // Conditional direction MIS uses the same HG/light PDFs on both sides.
     // Free-flight/closure/RR probabilities stay in the continuation weights;
     // mixing those probabilities into just one MIS side would be biased.
     previous_pdf=subsurface_phase_pdf(ray.direction,direction,medium_material.coat_factors.x);
     previous_delta=false;volume_anchor=true;anchor_position=position;anchor_direction=direction;
     // No boundary offset or owner mutation for a true interior event.
     ray=point_ray(position,direction,sample_seed(key,SAMPLE_CONTINUATION_ALPHA,depth));
     // A very short free flight may round back onto the exact owner boundary.
     // Preserve known owner-side classification without excluding any face.
     window=RayInterval(0.0,owners[medium_count-1u],NONE,0.0);
     if depth+1u>=p.misc.x {
      let probability=clamp(max(max(throughput.x,throughput.y),throughput.z)*indices[medium_count-1u]*indices[medium_count-1u],0.05,0.95);
      if sample_1d(key,SAMPLE_BEAUTY,4u*(group+2u),p.sampling.x)>=probability {break;}throughput/=probability;
     }
     continue;
    }
   } else {throughput*=exp(-sigma[medium_count-1u]*hit.distance);}
   if all(throughput==vec3<f32>(0.0)) {break;}
  }
  if hit.kind==0u {
   if depth==0u && p.state.w!=0u {return ThinPathSample(vec4<f32>(0.0),albedo,normal,0u);}
   var weight=1.0;if depth>0u && !previous_delta {weight=power_heuristic(previous_pdf,environment_probability()*environment_pdf(ray.direction));}
   let physical=thin_endpoint_physical(throughput,environment_radiance(ray.direction));
   if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
   let sum=thin_radiance_add(radiance,physical.value,weight);if sum.failure_mask!=0u {return thin_failure_sample(albedo,normal,sum.failure_mask);}radiance=sum.value;break;
  }
  if hit.kind==2u {
   let light=load_light(hit.light);
   if dot(cross(light.p1.xyz,light.p2.xyz),-ray.direction)>0.0 {
    var weight=1.0;if depth>0u && !previous_delta {var endpoint_ray=ray;var endpoint_hit=hit;
     if volume_anchor {endpoint_ray.origin=anchor_position;endpoint_hit.distance=length(ray.origin+ray.direction*hit.distance-anchor_position);}
     weight=power_heuristic(previous_pdf,emissive_pdf(endpoint_hit,endpoint_ray));}
    let physical=thin_endpoint_physical(throughput,light.emission.xyz);if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
    let sum=thin_radiance_add(radiance,physical.value,weight);if sum.failure_mask!=0u {return thin_failure_sample(albedo,normal,sum.failure_mask);}radiance=sum.value;
   }break;
  }
  var s=surface(hit,ray);let wo=-ray.direction;
  if depth==0u {albedo=vec4<f32>(s.base,1.0);normal=vec4<f32>(s.normal,0.0);}
  if any(s.emission>vec3<f32>(0.0)) {
   var weight=1.0;if depth>0u && !previous_delta {var endpoint_ray=ray;var endpoint_hit=hit;
     if volume_anchor {endpoint_ray.origin=anchor_position;endpoint_hit.distance=length(ray.origin+ray.direction*hit.distance-anchor_position);}
     weight=power_heuristic(previous_pdf,emissive_pdf(endpoint_hit,endpoint_ray));}
   let physical=thin_endpoint_physical(throughput,s.emission);if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
   let sum=thin_radiance_add(radiance,physical.value,weight);if sum.failure_mask!=0u {return thin_failure_sample(albedo,normal,sum.failure_mask);}radiance=sum.value;
  }
  let allow_d=diffuse_depth<p.settings.z;let allow_g=glossy_depth<p.settings.w;if !allow_d && !allow_g {break;}
  let instance=load_instance(hit.instance);let material=load_material(instance.header.y);let subsurface=material.flags.z==2u;var glass=material.flags.z!=0u;
  if glass {
   let face=triangles[hit.triangle];let u=clamp(hit.bary.x,0.0,1.0);let v=clamp(hit.bary.y,0.0,1.0-u);
   // Affine reconstruction preserves constant face coordinates. The bounds
   // only correct rounded barycentrics of an already accepted intersection.
   let local_point=face.positions[0].xyz+u*(face.positions[1].xyz-face.positions[0].xyz)+v*(face.positions[2].xyz-face.positions[0].xyz);
   s.position=point(instance.world,clamp(local_point,min(face.positions[0].xyz,min(face.positions[1].xyz,face.positions[2].xyz)),max(face.positions[0].xyz,max(face.positions[1].xyz,face.positions[2].xyz))));
  }
  var eta=1.0;var entering=false;var target_index=1.0;var target_sigma=vec3<f32>(0.0);
  var current_index=1.0;var current_sigma=vec3<f32>(0.0);
  if medium_count>0u {current_index=indices[medium_count-1u];current_sigma=sigma[medium_count-1u];}
  if glass {
   if !allow_g {break;}
   let tri=triangles[hit.triangle];let outward=geometric_normal(instance,tri.positions[1].xyz-tri.positions[0].xyz,tri.positions[2].xyz-tri.positions[0].xyz);
   entering=solid_qsign(solid_crossing_distance(local_ray(ray,instance),tri).denominator)<0;
   if entering {
    target_index=material.specular_color.w;target_sigma=material.coat_tint.xyz;
    for(var j=0u;j<medium_count;j++) {if owners[j]==hit.instance {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}}
   } else {
    if medium_count==0u {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
    if owners[medium_count-1u]!=hit.instance {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
    if medium_count>1u {target_index=indices[medium_count-2u];target_sigma=sigma[medium_count-2u];}
   }
   eta=target_index/current_index;
  }
  var randoms=sample_group(key,SAMPLE_BEAUTY,group+1u,p.sampling.x);
  if subsurface && entering {
   // Select the complete reflective or random-walk closure only on entry.
   // Exit is always the owned medium boundary and never pays weight again.
   let weight=material.coat_factors.y;
   let probability=round(weight*16777216.0)/16777216.0;
   glass=randoms.x<probability;
   if glass {throughput*=weight/probability;randoms.x=randoms.x/probability;}
   else {throughput*=(1.0-weight)/(1.0-probability);randoms.x=(randoms.x-probability)/(1.0-probability);}
  }
  // The scattering closure crosses the actual geometric boundary. Interpolated
  // shading normals cannot redefine a participating medium or its interface.
  // The reflective mixture component keeps its ordinary PBR shading normal.
  if subsurface && glass {s.normal=s.geometric;}
  let frame=basis(s.normal);let local_wo=transpose(frame)*wo;let alpha=s.roughness*s.roughness;
  var opaque:BsdfState;if !glass {opaque=prepare_bsdf(s,wo,allow_d,allow_g);}
  var direct:LightSample;
  if !subsurface {direct=sample_light(s.position,sample_group(key,SAMPLE_BEAUTY,group,p.sampling.x));}
  // Subsurface entry/exit uses only closure sampling. This first estimator has
  // no boundary/volume NEE, so its endpoint contribution must not be MIS-dimmed.
  if !subsurface && direct.pdf>0.0 && any(direct.radiance>vec3<f32>(0.0)) {
   var value=vec3<f32>(0.0);var pdf=0.0;var cosine=dot(s.normal,direct.direction);var shadow_sigma=current_sigma;
   if glass {
    let evaluated=solid_eval(alpha,eta,local_wo,transpose(frame)*direct.direction);value=vec3<f32>(evaluated.value);pdf=evaluated.pdf;
    if cosine<0.0 {shadow_sigma=target_sigma;}
    cosine=abs(cosine);
   } else {let evaluated=evaluate_prepared_bsdf(s,opaque,wo,direct.direction,allow_d,allow_g);value=evaluated.value;pdf=evaluated.pdf;}
   if pdf>0.0 && cosine>0.0 {
    let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
    let side=select(-1.0,1.0,dot(s.geometric,direct.direction)>0.0);
    let shadow=shadow_connection(s.position+side*s.geometric*epsilon,direct,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth));
    if !shadow.valid {return thin_failure_sample(albedo,normal,THIN_PATH_INPUT);}
    if !shadow_scene(shadow.ray,shadow.maximum) {
     var weight=1.0;if direct.delta==0u && depth+1u<p.settings.y {weight=power_heuristic(direct.pdf,pdf);}
     let attenuation=exp(-shadow_sigma*direct.distance);
     let physical=thin_nee_physical(throughput,value,direct.radiance,attenuation,cosine,direct.pdf);
     if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
     let sum=thin_radiance_add(radiance,physical.value,weight);if sum.failure_mask!=0u {return thin_failure_sample(albedo,normal,sum.failure_mask);}radiance=sum.value;
    }
   }
  }
  if depth+1u>=p.settings.y {break;}
  var sampled:BsdfSample;var transmitted=false;
  if glass {
   let candidate=solid_sample(alpha,eta,local_wo,u32(randoms.x*16777216.0),randoms.yz);
   if candidate.fault!=0u {return thin_failure_sample(albedo,normal,candidate.fault);}
   let wi=safe_normalize(frame*candidate.direction);
   if (candidate.transmitted && dot(wi,s.geometric)>=0.0) || (!candidate.transmitted && dot(wi,s.geometric)<=0.0) {break;}
   sampled=BsdfSample(wi,vec3<f32>(candidate.weight),candidate.pdf,candidate.delta,true);transmitted=candidate.transmitted;
  } else {sampled=sample_prepared_bsdf(s,opaque,wo,allow_d,allow_g,randoms.x,randoms.yz);}
  if sampled.pdf<=0.0 {break;}
  if sampled.glossy {glossy_depth++;} else {diffuse_depth++;}
  for(var c=0u;c<3u;c++) {
   let product=thin_bsdf_checked_product(throughput[c],sampled.weight[c]);if product.fault_mask!=0u {return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);}throughput[c]=product.value;
  }
  if glass && transmitted {
   if entering {
    if medium_count==8u {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
    owners[medium_count]=hit.instance;indices[medium_count]=target_index;sigma[medium_count]=target_sigma;medium_count++;
   } else {medium_count--;}
  }
  // A matched-index boundary is a straight delta connection, not a new
  // scattering anchor. Preserve both direction and HG PDF through it.
  let preserve_anchor=volume_anchor && glass && transmitted && eta==1.0;
  if preserve_anchor {sampled.direction=anchor_direction;}
  else {volume_anchor=false;previous_pdf=sampled.pdf;previous_delta=sampled.delta || subsurface;}
  if !all(throughput<vec3<f32>(1e25)) || any(throughput<vec3<f32>(0.0)) {return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);}
  if all(throughput==vec3<f32>(0.0)) {break;}
  if depth+1u>=p.misc.x {
   var eta_scale=1.0;if medium_count>0u {eta_scale=indices[medium_count-1u]*indices[medium_count-1u];}
   let probability=clamp(max(max(throughput.x,throughput.y),throughput.z)*eta_scale,0.05,0.95);
   if sample_1d(key,SAMPLE_BEAUTY,4u*(group+2u),p.sampling.x)>=probability {break;}
   throughput/=probability;
  }
  let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
  let side=select(-1.0,1.0,dot(sampled.direction,s.geometric)>0.0);
  if glass {
   // Preserve the geometric optical segment at sharp adjacent faces. A normal
   // offset can jump past a second boundary near an edge. A straight departing
   // ray cannot reintersect its previous planar primitive, so exclude that
   // primitive rather than skipping a positive world-distance interval.
   ray=point_ray(s.position,sampled.direction,sample_seed(key,SAMPLE_CONTINUATION_ALPHA,depth));
   window=RayInterval(0.0,hit.instance,hit.triangle,0.0);
  } else {
   ray=point_ray(s.position+side*s.geometric*epsilon,sampled.direction,sample_seed(key,SAMPLE_CONTINUATION_ALPHA,depth));window=ray_interval_none();
  }
 }
 return ThinPathSample(vec4<f32>(radiance,1.0),albedo,normal,0u);
}
