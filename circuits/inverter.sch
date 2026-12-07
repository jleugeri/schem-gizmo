v {xschem version=3.4.5 file_version=1.2}
G {}
K {}
V {}
S {}
E {}
C {devices/vsource.sym} -160 60 0 0 {name=Vin value=0.9}
C {devices/gnd.sym} -160 120 0 0 {name=gnd1 lab=GND}
C {devices/pmos.sym} 80 -60 0 0 {name=Mp W=2u L=180n m=1}
C {devices/nmos.sym} 80 60 0 0 {name=Mn W=1u L=180n m=1}
C {devices/vdd.sym} 100 -120 0 0 {name=vdd1 lab=VDD}
C {devices/gnd.sym} 100 120 0 0 {name=gnd2 lab=GND}
C {devices/lab_pin.sym} -60 0 0 0 {name=p_x lab=x}
C {devices/opin.sym} 180 0 0 0 {name=p_y lab=y}
N -160 90 -160 120 {lab=GND}
N -160 30 -160 0 {lab=x}
N -160 0 40 0 {lab=x}
N 40 -60 40 60 {lab=x}
N 40 -60 60 -60 {lab=x}
N 40 60 60 60 {lab=x}
N 100 -120 100 -90 {lab=VDD}
N 100 -30 100 30 {lab=y}
N 100 0 180 0 {lab=y}
N 100 90 100 120 {lab=GND}
